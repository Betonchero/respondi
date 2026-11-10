//! Decoding Interactions SSE events into neutral events.

use std::collections::{BTreeMap, VecDeque};

use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};
use respondi_core::UpstreamError;
use respondi_ir::{Event, Usage};
use serde::Deserialize;

use crate::response::{
    Content, ErrorBody, InteractionUsage, finish_from_status, usage_from_interaction,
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

/// Stateful decoder for Interactions streaming events.
#[derive(Debug, Default)]
pub struct InteractionStreamDecoder {
    usage: Option<Usage>,
    status: Option<String>,
    steps: BTreeMap<usize, StepState>,
    saw_tool_call: bool,
    finalized: bool,
}

#[derive(Debug, Default)]
struct StepState {
    type_: String,
    id: Option<String>,
    name: Option<String>,
    arguments: String,
    started: bool,
    stopped: bool,
}

impl InteractionStreamDecoder {
    /// Create a decoder for one streamed interaction.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode one SSE data payload.
    pub fn on_data(&mut self, data: &str) -> Result<Vec<Event>, UpstreamError> {
        let event: StreamEvent = serde_json::from_str(data).map_err(|error| {
            UpstreamError::Protocol(format!("invalid interaction stream event: {error}"))
        })?;

        if let Some(error) = event.error {
            return Err(UpstreamError::Status {
                status: 502,
                code: error.code,
                message: error
                    .message
                    .unwrap_or_else(|| "upstream reported an error".to_owned()),
                param: None,
            });
        }

        if let Some(usage) = event.usage {
            self.usage = Some(usage_from_interaction(usage));
        }
        if let Some(metadata) = event.metadata
            && let Some(usage) = metadata.total_usage
        {
            self.usage = Some(usage_from_interaction(usage));
        }

        let mut events = Vec::new();
        match event.event_type.as_str() {
            "step.start" => {
                if let (Some(index), Some(step)) = (event.index, event.step) {
                    self.on_step_start(index, step, &mut events);
                }
            }
            "step.delta" => {
                if let (Some(index), Some(delta)) = (event.index, event.delta) {
                    self.on_step_delta(index, delta, &mut events);
                }
            }
            "step.stop" => {
                if let Some(index) = event.index {
                    self.on_step_stop(index, &mut events);
                }
            }
            "interaction.status_update" => {
                if let Some(status) = event.status {
                    self.status = Some(status);
                }
            }
            "interaction.completed" => {
                if let Some(interaction) = event.interaction {
                    if let Some(status) = interaction.status {
                        self.status = Some(status);
                    }
                    if let Some(usage) = interaction.usage {
                        self.usage = Some(usage_from_interaction(usage));
                    }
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
        for (index, state) in std::mem::take(&mut self.steps) {
            if state.type_ == "function_call" && state.started && !state.stopped {
                events.push(Event::ToolCallEnd {
                    index,
                    call_id: state.id.unwrap_or_else(|| format!("call_{index}")),
                    name: state.name.unwrap_or_default(),
                    arguments: state.arguments,
                });
            }
        }

        if let Some(usage) = self.usage.take() {
            events.push(Event::Usage(usage));
        }
        events.push(Event::Finish(finish_from_status(
            self.status.as_deref(),
            self.saw_tool_call,
        )));
        events
    }

    fn on_step_start(&mut self, index: usize, step: StreamStep, events: &mut Vec<Event>) {
        let type_ = step.type_.unwrap_or_default();
        let state = self.steps.entry(index).or_default();
        if !type_.is_empty() {
            state.type_ = type_;
        }
        if step.id.is_some() {
            state.id = step.id;
        }
        if step.name.is_some() {
            state.name = step.name;
        }

        if state.type_ == "function_call"
            && !state.started
            && let (Some(id), Some(name)) = (state.id.clone(), state.name.clone())
        {
            state.started = true;
            self.saw_tool_call = true;
            events.push(Event::ToolCallStart { index, id, name });
        }
    }

    fn on_step_delta(&mut self, index: usize, delta: Delta, events: &mut Vec<Event>) {
        match delta.type_.as_str() {
            "text" => {
                if let Some(text) = delta.text.filter(|text| !text.is_empty()) {
                    if self
                        .steps
                        .get(&index)
                        .is_some_and(|state| state.type_ == "thought")
                    {
                        events.push(Event::ReasoningDelta(text));
                    } else {
                        events.push(Event::TextDelta(text));
                    }
                }
            }
            "arguments_delta" => {
                if let Some(arguments) = delta.arguments.filter(|value| !value.is_empty()) {
                    let state = self.steps.entry(index).or_default();
                    state.arguments.push_str(&arguments);
                    events.push(Event::ToolCallDelta { index, arguments });
                }
            }
            "thought_signature" => {
                if let Some(signature) = delta.signature.filter(|value| !value.is_empty()) {
                    events.push(Event::ReasoningSignature(signature));
                }
            }
            "thought_summary" => {
                if let Some(content) = delta.content
                    && let Some(text) = crate::response::content_text(content)
                {
                    events.push(Event::ReasoningSummaryDelta(text));
                }
            }
            _ => {}
        }
    }

    fn on_step_stop(&mut self, index: usize, events: &mut Vec<Event>) {
        let Some(state) = self.steps.get_mut(&index) else {
            return;
        };
        if state.type_ != "function_call" || state.stopped {
            return;
        }
        state.stopped = true;

        let Some(id) = state.id.clone() else {
            return;
        };
        if !state.started {
            state.started = true;
            self.saw_tool_call = true;
            events.push(Event::ToolCallStart {
                index,
                id: id.clone(),
                name: state.name.clone().unwrap_or_default(),
            });
        }
        events.push(Event::ToolCallEnd {
            index,
            call_id: id,
            name: state.name.clone().unwrap_or_default(),
            arguments: state.arguments.clone(),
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
            InteractionStreamDecoder::new(),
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
    event_type: String,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    step: Option<StreamStep>,
    #[serde(default)]
    delta: Option<Delta>,
    #[serde(default)]
    interaction: Option<StreamInteraction>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    usage: Option<InteractionUsage>,
    #[serde(default)]
    metadata: Option<Metadata>,
    #[serde(default)]
    error: Option<ErrorBody>,
}

#[derive(Debug, Deserialize)]
struct StreamStep {
    #[serde(rename = "type")]
    type_: Option<String>,
    id: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Delta {
    #[serde(rename = "type")]
    type_: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    content: Option<Content>,
}

#[derive(Debug, Deserialize)]
struct StreamInteraction {
    status: Option<String>,
    usage: Option<InteractionUsage>,
}

#[derive(Debug, Deserialize)]
struct Metadata {
    total_usage: Option<InteractionUsage>,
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
