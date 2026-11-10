//! Decoding Anthropic Messages SSE events into neutral events.

use std::collections::{BTreeMap, VecDeque};

use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};
use respondi_core::UpstreamError;
use respondi_ir::Event;
use serde::Deserialize;

use crate::request::redacted_content;
use crate::response::{
    AnthropicUsage, ContentBlock, ErrorBody, MessageEnvelope, finish_from_stop_reason,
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

/// Stateful decoder for one streamed Messages response.
#[derive(Debug, Default)]
pub struct MessageStreamDecoder {
    usage: AnthropicUsage,
    stop_reason: Option<String>,
    blocks: BTreeMap<usize, BlockState>,
    saw_tool_call: bool,
    finalized: bool,
}

#[derive(Debug, Default)]
struct BlockState {
    kind: String,
    id: Option<String>,
    name: Option<String>,
    arguments: String,
    started: bool,
    stopped: bool,
}

impl MessageStreamDecoder {
    /// Create a decoder for one streamed message.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode one SSE data payload.
    pub fn on_data(&mut self, data: &str) -> Result<Vec<Event>, UpstreamError> {
        let event: StreamEvent = serde_json::from_str(data).map_err(|error| {
            UpstreamError::Protocol(format!("invalid Anthropic stream event: {error}"))
        })?;

        if let Some(error) = event.error {
            return Err(UpstreamError::Status {
                status: 502,
                code: error.type_.or(error.code),
                message: error
                    .message
                    .unwrap_or_else(|| "upstream reported an error".to_owned()),
                param: None,
            });
        }

        if let Some(message) = event.message {
            if let Some(usage) = message.usage {
                self.usage.merge(usage);
            }
            if let Some(stop_reason) = message.stop_reason {
                self.stop_reason = Some(stop_reason);
            }
        }
        if let Some(usage) = event.usage {
            self.usage.merge(usage);
        }

        let mut events = Vec::new();
        match event.type_.as_str() {
            "content_block_start" => {
                if let (Some(index), Some(block)) = (event.index, event.content_block) {
                    self.on_block_start(index, block, &mut events);
                }
            }
            "content_block_delta" => {
                if let (Some(index), Some(delta)) = (event.index, event.delta) {
                    self.on_block_delta(index, delta, &mut events);
                }
            }
            "content_block_stop" => {
                if let Some(index) = event.index {
                    self.on_block_stop(index, &mut events);
                }
            }
            "message_delta" => {
                if let Some(delta) = event.delta
                    && let Some(stop_reason) = delta.stop_reason
                {
                    self.stop_reason = Some(stop_reason);
                }
            }
            _ => {}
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
        for (index, state) in std::mem::take(&mut self.blocks) {
            if state.stopped {
                continue;
            }
            if state.kind == "thinking" || state.kind == "redacted_thinking" {
                events.push(Event::ReasoningEnd);
                continue;
            }
            if state.kind != "tool_use" {
                continue;
            }
            let id = state.id.unwrap_or_else(|| format!("toolu_{index}"));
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
                arguments: if state.arguments.is_empty() {
                    "{}".to_owned()
                } else {
                    state.arguments
                },
            });
        }

        if let Some(usage) = self.usage.to_usage() {
            events.push(Event::Usage(usage));
        }
        events.push(Event::Finish(finish_from_stop_reason(
            self.stop_reason.as_deref(),
            self.saw_tool_call,
        )));
        events
    }

    fn on_block_start(&mut self, index: usize, block: ContentBlock, events: &mut Vec<Event>) {
        let kind = block.type_.clone();
        let mut start_tool = None;

        {
            let state = self.blocks.entry(index).or_default();
            state.kind = kind.clone();
            if let Some(id) = block.id {
                state.id = Some(id);
            }
            if let Some(name) = block.name {
                state.name = Some(name);
            }

            if kind == "tool_use"
                && !state.started
                && let (Some(id), Some(name)) = (state.id.clone(), state.name.clone())
            {
                state.started = true;
                start_tool = Some((id, name));
            }
        }

        if let Some((id, name)) = start_tool {
            self.saw_tool_call = true;
            events.push(Event::ToolCallStart { index, id, name });
        }

        match kind.as_str() {
            "text" => {
                if let Some(text) = block.text.filter(|text| !text.is_empty()) {
                    events.push(Event::TextDelta(text));
                }
            }
            "thinking" => {
                if let Some(text) = block.thinking.filter(|text| !text.is_empty()) {
                    events.push(Event::ReasoningSummaryDelta(text));
                }
                if let Some(signature) = block.signature.filter(|value| !value.is_empty()) {
                    events.push(Event::ReasoningSignature(signature));
                }
            }
            "redacted_thinking" => {
                if let Some(data) = block.data.filter(|data| !data.is_empty()) {
                    events.push(Event::ReasoningSignature(redacted_content(&data)));
                }
            }
            _ => {}
        }
    }

    fn on_block_delta(&mut self, index: usize, delta: StreamDelta, events: &mut Vec<Event>) {
        match delta.type_.as_deref() {
            Some("text_delta") => {
                if let Some(text) = delta.text.filter(|text| !text.is_empty()) {
                    events.push(Event::TextDelta(text));
                }
            }
            Some("thinking_delta") => {
                if let Some(text) = delta.thinking.filter(|text| !text.is_empty()) {
                    events.push(Event::ReasoningSummaryDelta(text));
                }
            }
            Some("signature_delta") => {
                if let Some(signature) = delta.signature.filter(|value| !value.is_empty()) {
                    events.push(Event::ReasoningSignature(signature));
                }
            }
            Some("input_json_delta") => {
                if let Some(arguments) = delta.partial_json.filter(|value| !value.is_empty()) {
                    let state = self.blocks.entry(index).or_default();
                    state.arguments.push_str(&arguments);
                    events.push(Event::ToolCallDelta { index, arguments });
                }
            }
            _ => {}
        }
    }

    fn on_block_stop(&mut self, index: usize, events: &mut Vec<Event>) {
        let (kind, started, id, name, arguments) = {
            let Some(state) = self.blocks.get_mut(&index) else {
                return;
            };
            if state.stopped {
                return;
            }
            state.stopped = true;
            (
                state.kind.clone(),
                state.started,
                state.id.clone(),
                state.name.clone(),
                state.arguments.clone(),
            )
        };

        if kind == "thinking" || kind == "redacted_thinking" {
            events.push(Event::ReasoningEnd);
            return;
        }
        if kind != "tool_use" {
            return;
        }

        let Some(id) = id else {
            return;
        };
        let name = name.unwrap_or_default();
        let arguments = if arguments.is_empty() {
            "{}".to_owned()
        } else {
            arguments
        };

        if !started {
            self.saw_tool_call = true;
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
            arguments,
        });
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
            MessageStreamDecoder::new(),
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
struct StreamEvent {
    #[serde(rename = "type")]
    type_: String,
    #[serde(default)]
    message: Option<MessageEnvelope>,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    content_block: Option<ContentBlock>,
    #[serde(default)]
    delta: Option<StreamDelta>,
    #[serde(default)]
    usage: Option<AnthropicUsage>,
    #[serde(default)]
    error: Option<ErrorBody>,
}

#[derive(Debug, Deserialize)]
struct StreamDelta {
    #[serde(rename = "type")]
    type_: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    partial_json: Option<String>,
    #[serde(default)]
    stop_reason: Option<String>,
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
