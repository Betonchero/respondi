//! Decoding Chat Completions SSE chunks into neutral events.

use std::collections::{BTreeMap, VecDeque};

use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};
use respondi_core::UpstreamError;
use respondi_ir::{Event, Finish, Usage};
use serde::Deserialize;

use crate::response::{
    ChatReasoningDetail, ChatUsage, ErrorBody, finish_from_reason, usage_from_chat,
};

/// Parses server-sent-event frames from a byte stream.
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: Vec<u8>,
    data: Vec<String>,
    pending: VecDeque<String>,
}

impl SseParser {
    /// Create an empty parser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes, buffering any incomplete line.
    pub fn feed(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
        self.drain_lines(false);
    }

    /// Finish the stream, emitting any trailing event.
    pub fn finish(&mut self) {
        self.drain_lines(true);
        if !self.data.is_empty() {
            self.pending.push_back(self.data.join("\n"));
            self.data.clear();
        }
    }

    /// Take the next complete data payload.
    pub fn pop(&mut self) -> Option<String> {
        self.pending.pop_front()
    }

    fn drain_lines(&mut self, at_end: bool) {
        while let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut line = self.buffer.drain(..=position).collect::<Vec<_>>();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            self.process_line(&line);
        }

        if at_end && !self.buffer.is_empty() {
            let mut line = std::mem::take(&mut self.buffer);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            self.process_line(&line);
        }
    }

    fn process_line(&mut self, line: &str) {
        if line.is_empty() {
            if !self.data.is_empty() {
                self.pending.push_back(self.data.join("\n"));
                self.data.clear();
            }
            return;
        }
        if line.starts_with(':') {
            return;
        }

        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        if field == "data" {
            self.data.push(value.to_owned());
        }
    }
}

/// Stateful decoder for Chat Completions streaming chunks.
#[derive(Debug, Default)]
pub struct ChatStreamDecoder {
    usage: Option<Usage>,
    finish: Option<Finish>,
    tool_calls: BTreeMap<usize, ToolCallState>,
    finalized: bool,
}

#[derive(Debug, Default)]
struct ToolCallState {
    id: Option<String>,
    name: Option<String>,
    arguments: String,
    started: bool,
}

impl ChatStreamDecoder {
    /// Create a decoder for one streamed completion.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode one SSE data payload.
    pub fn on_data(&mut self, data: &str) -> Result<Vec<Event>, UpstreamError> {
        let chunk: ChatStreamChunk = serde_json::from_str(data).map_err(|error| {
            UpstreamError::Protocol(format!("invalid chat completion chunk: {error}"))
        })?;

        if let Some(error) = chunk.error {
            return Err(UpstreamError::Status {
                status: 502,
                code: error.code,
                message: error
                    .message
                    .unwrap_or_else(|| "upstream reported an error".to_owned()),
                param: error.param,
            });
        }

        if let Some(usage) = chunk.usage {
            self.usage = Some(usage_from_chat(usage));
        }

        let mut events = Vec::new();
        for choice in chunk.choices {
            let delta = choice.delta;
            events.extend(reasoning_events(&delta));
            if let Some(content) = delta.content
                && !content.is_empty()
            {
                events.push(Event::TextDelta(content));
            }
            if let Some(tool_calls) = delta.tool_calls {
                for call in tool_calls {
                    self.handle_tool_call(call, &mut events);
                }
            }
            if let Some(reason) = choice.finish_reason {
                self.finish = Some(finish_from_reason(Some(&reason)));
            }
        }

        Ok(events)
    }

    /// Emit any remaining tool-call endings, usage, and the finish event.
    pub fn finalize(&mut self) -> Vec<Event> {
        if self.finalized {
            return Vec::new();
        }
        self.finalized = true;

        let mut events = Vec::new();
        for (index, state) in std::mem::take(&mut self.tool_calls) {
            let id = state.id.unwrap_or_else(|| format!("call_{index}"));
            let name = state.name.unwrap_or_default();
            if !state.started {
                events.push(Event::ToolCallStart {
                    index,
                    id: id.clone(),
                    name: name.clone(),
                });
            }
            events.push(Event::ToolCallEnd {
                index,
                call_id: id,
                name,
                arguments: state.arguments,
            });
        }

        if let Some(usage) = self.usage.take() {
            events.push(Event::Usage(usage));
        }
        events.push(Event::Finish(self.finish.take().unwrap_or(Finish::Stop)));
        events
    }

    fn handle_tool_call(&mut self, call: ChatStreamToolCall, events: &mut Vec<Event>) {
        let state = self.tool_calls.entry(call.index).or_default();
        if let Some(id) = call.id
            && !id.is_empty()
        {
            state.id = Some(id);
        }

        let arguments = call.function.and_then(|function| {
            if let Some(name) = function.name
                && !name.is_empty()
            {
                state.name = Some(name);
            }
            function.arguments
        });

        if !state.started
            && let (Some(id), Some(name)) = (state.id.clone(), state.name.clone())
        {
            state.started = true;
            events.push(Event::ToolCallStart {
                index: call.index,
                id,
                name,
            });
        }

        if let Some(arguments) = arguments
            && !arguments.is_empty()
        {
            state.arguments.push_str(&arguments);
            events.push(Event::ToolCallDelta {
                index: call.index,
                arguments,
            });
        }
    }
}

/// Turn a byte stream into SSE data payloads.
pub fn data_stream<S>(bytes: S) -> impl Stream<Item = Result<String, UpstreamError>> + Send
where
    S: Stream<Item = Result<Bytes, reqwest::Error>> + Send + 'static,
{
    stream::unfold(
        (Box::pin(bytes), SseParser::new(), false),
        |(mut bytes, mut parser, mut done)| async move {
            loop {
                if let Some(data) = parser.pop() {
                    return Some((Ok(data), (bytes, parser, done)));
                }
                if done {
                    return None;
                }
                match bytes.next().await {
                    Some(Ok(chunk)) => parser.feed(&chunk),
                    Some(Err(error)) => {
                        done = true;
                        return Some((
                            Err(crate::client::map_reqwest_error(error)),
                            (bytes, parser, done),
                        ));
                    }
                    None => {
                        parser.finish();
                        done = true;
                    }
                }
            }
        },
    )
}

/// Turn SSE data payloads into neutral events.
pub fn event_stream<S>(data: S) -> impl Stream<Item = Result<Event, UpstreamError>> + Send
where
    S: Stream<Item = Result<String, UpstreamError>> + Send + 'static,
{
    stream::unfold(
        (
            Box::pin(data),
            ChatStreamDecoder::new(),
            VecDeque::new(),
            false,
        ),
        |(mut data, mut decoder, mut queue, mut done)| async move {
            loop {
                if let Some(event) = queue.pop_front() {
                    return Some((event, (data, decoder, queue, done)));
                }
                if done {
                    return None;
                }
                match data.next().await {
                    Some(Ok(payload)) => {
                        if payload.trim() == "[DONE]" {
                            queue.extend(decoder.finalize().into_iter().map(Ok));
                            done = true;
                        } else {
                            match decoder.on_data(&payload) {
                                Ok(events) => queue.extend(events.into_iter().map(Ok)),
                                Err(error) => {
                                    queue.push_back(Err(error));
                                    done = true;
                                }
                            }
                        }
                    }
                    Some(Err(error)) => {
                        queue.push_back(Err(error));
                        done = true;
                    }
                    None => {
                        queue.extend(decoder.finalize().into_iter().map(Ok));
                        done = true;
                    }
                }
            }
        },
    )
}

#[derive(Debug, Deserialize)]
struct ChatStreamChunk {
    #[serde(default)]
    choices: Vec<ChatStreamChoice>,
    usage: Option<ChatUsage>,
    error: Option<ErrorBody>,
}

#[derive(Debug, Deserialize)]
struct ChatStreamChoice {
    #[serde(default)]
    delta: ChatStreamDelta,
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatStreamDelta {
    content: Option<String>,
    reasoning_content: Option<String>,
    reasoning: Option<String>,
    reasoning_details: Option<Vec<ChatReasoningDetail>>,
    tool_calls: Option<Vec<ChatStreamToolCall>>,
}

#[derive(Debug, Deserialize)]
struct ChatStreamToolCall {
    index: usize,
    id: Option<String>,
    function: Option<ChatStreamFunction>,
}

#[derive(Debug, Deserialize)]
struct ChatStreamFunction {
    name: Option<String>,
    arguments: Option<String>,
}

fn reasoning_events(delta: &ChatStreamDelta) -> Vec<Event> {
    if let Some(text) = delta
        .reasoning_content
        .as_deref()
        .filter(|text| !text.is_empty())
    {
        return vec![Event::ReasoningDelta(text.to_owned())];
    }
    if let Some(text) = delta.reasoning.as_deref().filter(|text| !text.is_empty()) {
        return vec![Event::ReasoningDelta(text.to_owned())];
    }

    let Some(details) = delta.reasoning_details.as_ref() else {
        return Vec::new();
    };

    let mut events = Vec::new();
    for detail in details {
        let Some(text) = detail.text.as_deref().filter(|text| !text.is_empty()) else {
            continue;
        };
        if detail.type_.as_deref() == Some("reasoning.summary") {
            events.push(Event::ReasoningSummaryDelta(text.to_owned()));
        } else {
            events.push(Event::ReasoningDelta(text.to_owned()));
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::SseParser;

    #[test]
    fn decodes_utf8_split_at_every_byte_offset() {
        let payload = "data: {\"text\":\"héllo → 世界\"}\n\n";
        let expected = "{\"text\":\"héllo → 世界\"}";
        let bytes = payload.as_bytes();

        for split in 0..=bytes.len() {
            let mut parser = SseParser::new();
            parser.feed(&bytes[..split]);
            parser.feed(&bytes[split..]);
            parser.finish();

            assert_eq!(parser.pop().as_deref(), Some(expected), "split at {split}");
            assert_eq!(parser.pop(), None, "split at {split}");
        }
    }

    #[test]
    fn replaces_invalid_utf8_with_replacement_character() {
        let mut parser = SseParser::new();
        parser.feed(b"data: a\xffb\n\n");
        parser.finish();

        assert_eq!(parser.pop().as_deref(), Some("a\u{fffd}b"));
    }
}
