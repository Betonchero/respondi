//! Decoding OpenAI Responses SSE events into neutral events.

use std::collections::{BTreeMap, VecDeque};

use bytes::Bytes;
use futures_util::{Stream, StreamExt, stream};
use respondi_core::{ReasoningFormat, UpstreamError};
use respondi_ir::{Event, Usage};
use serde::Deserialize;

use crate::response::{
    OutputItem, ResponseEnvelope, finish_from_status, status_error, usage_from_responses,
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

/// Stateful decoder for OpenAI Responses streaming events.
#[derive(Debug, Default)]
pub struct ResponsesStreamDecoder {
    usage: Option<Usage>,
    status: Option<String>,
    incomplete_reason: Option<String>,
    saw_tool_call: bool,
    tool_calls: BTreeMap<usize, ToolCallState>,
    reasoning: BTreeMap<usize, ReasoningState>,
    reasoning_format: ReasoningFormat,
    finalized: bool,
}

#[derive(Debug, Default)]
struct ToolCallState {
    id: String,
    name: String,
    arguments: String,
    started: bool,
    stopped: bool,
}

#[derive(Debug, Default)]
struct ReasoningState {
    id: Option<String>,
    format: Option<String>,
    had_delta: bool,
    had_raw: bool,
    started: bool,
}

impl ResponsesStreamDecoder {
    /// Create a decoder for one streamed response.
    ///
    /// Encrypted reasoning is dropped; only raw traces are decoded. Use
    /// [`Self::new_with`] to select a different reasoning policy.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a decoder with an explicit reasoning policy.
    pub fn new_with(reasoning_format: ReasoningFormat) -> Self {
        Self {
            reasoning_format,
            ..Self::default()
        }
    }

    /// Decode one SSE data payload.
    pub fn on_data(&mut self, data: &str) -> Result<Vec<Event>, UpstreamError> {
        let event: StreamEvent = serde_json::from_str(data).map_err(|error| {
            UpstreamError::Protocol(format!("invalid OpenAI Responses stream event: {error}"))
        })?;

        if let Some(response) = event.response {
            if let Some(error) = response.error {
                return Err(status_error(error));
            }
            if response.status.as_deref() == Some("failed") {
                return Err(UpstreamError::Protocol(
                    "upstream returned a failed response without an error".to_owned(),
                ));
            }
            if let Some(status) = response.status {
                self.status = Some(status);
            }
            if let Some(details) = response.incomplete_details
                && let Some(reason) = details.reason
            {
                self.incomplete_reason = Some(reason);
            }
            if let Some(usage) = response.usage {
                self.usage = Some(usage_from_responses(usage));
            }
        }

        if event.type_ == "error" {
            return Err(UpstreamError::Status {
                status: 502,
                code: event.code,
                message: event
                    .message
                    .unwrap_or_else(|| "upstream reported an error".to_owned()),
                param: event.param,
            });
        }

        let mut events = Vec::new();
        match event.type_.as_str() {
            "response.output_item.added" => {
                if let Some(item) = event.item {
                    self.on_item_added(event.output_index.unwrap_or(0), item, &mut events);
                }
            }
            "response.output_item.done" => {
                if let Some(item) = event.item {
                    self.on_item_done(event.output_index.unwrap_or(0), item, &mut events);
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                if let Some(delta) = event.delta.filter(|delta| !delta.is_empty()) {
                    events.push(Event::TextDelta(delta));
                }
            }
            "response.reasoning_summary_text.delta" => {
                if let Some(delta) = event.delta.filter(|delta| !delta.is_empty()) {
                    self.mark_reasoning_delta(event.output_index);
                    events.push(Event::ReasoningSummaryDelta(delta));
                }
            }
            "response.reasoning_text.delta" => {
                if let Some(delta) = event.delta.filter(|delta| !delta.is_empty()) {
                    self.mark_reasoning_delta(event.output_index);
                    if let Some(index) = event.output_index {
                        self.reasoning.entry(index).or_default().had_raw = true;
                    }
                    events.push(Event::ReasoningDelta(delta));
                }
            }
            "response.function_call_arguments.delta" => {
                if let (Some(index), Some(delta)) = (event.output_index, event.delta)
                    && !delta.is_empty()
                {
                    let state = self.tool_calls.entry(index).or_default();
                    state.arguments.push_str(&delta);
                    events.push(Event::ToolCallDelta {
                        index,
                        arguments: delta,
                    });
                }
            }
            "response.function_call_arguments.done" => {
                if let Some(index) = event.output_index {
                    self.finish_tool_call(index, None, None, event.arguments, &mut events);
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
        for index in self.tool_calls.keys().copied().collect::<Vec<_>>() {
            self.finish_tool_call(index, None, None, None, &mut events);
        }
        for state in std::mem::take(&mut self.reasoning).into_values() {
            if !state.started {
                events.push(Event::ReasoningStart { id: state.id });
            }
            if let Some(format) = state.format {
                events.push(Event::ReasoningFormat(format));
            }
            events.push(Event::ReasoningEnd);
        }

        if let Some(usage) = self.usage.take() {
            events.push(Event::Usage(usage));
        }
        events.push(Event::Finish(finish_from_status(
            self.status.as_deref(),
            self.incomplete_reason.as_deref(),
            self.saw_tool_call,
        )));
        events
    }

    fn on_item_added(&mut self, index: usize, item: OutputItem, events: &mut Vec<Event>) {
        match item {
            OutputItem::FunctionCall {
                id,
                call_id,
                name,
                arguments,
            } => {
                let arguments = arguments.unwrap_or_default();
                let state = self.tool_calls.entry(index).or_default();
                if let Some(call_id) = call_id.or(id).filter(|value| !value.is_empty()) {
                    state.id = call_id;
                }
                if let Some(name) = name.filter(|value| !value.is_empty()) {
                    state.name = name;
                }
                if !arguments.is_empty() {
                    state.arguments.push_str(&arguments);
                }

                if !state.started && (!state.id.is_empty() || !state.name.is_empty()) {
                    state.started = true;
                    self.saw_tool_call = true;
                    events.push(Event::ToolCallStart {
                        index,
                        id: state.id.clone(),
                        name: state.name.clone(),
                    });
                }

                if !arguments.is_empty() {
                    events.push(Event::ToolCallDelta { index, arguments });
                }
            }
            OutputItem::Reasoning { id, format, .. } => {
                let format = match &self.reasoning_format {
                    ReasoningFormat::Disabled => None,
                    ReasoningFormat::Infer => format.filter(|value| !value.is_empty()),
                    ReasoningFormat::Fixed(value) => Some(value.clone()),
                };
                let state = self.reasoning.entry(index).or_default();
                if let Some(id) = id.filter(|value| !value.is_empty()) {
                    state.id = Some(id);
                }
                if let Some(format) = format {
                    state.format = Some(format);
                }
                if !state.started {
                    state.started = true;
                    events.push(Event::ReasoningStart {
                        id: state.id.clone(),
                    });
                    if let Some(format) = &state.format {
                        events.push(Event::ReasoningFormat(format.clone()));
                    }
                }
            }
            OutputItem::Message { .. } | OutputItem::Other => {}
        }
    }

    fn on_item_done(&mut self, index: usize, item: OutputItem, events: &mut Vec<Event>) {
        match item {
            OutputItem::FunctionCall {
                id,
                call_id,
                name,
                arguments,
            } => {
                self.finish_tool_call(index, call_id.or(id), name, arguments, events);
            }
            OutputItem::Reasoning {
                id,
                summary,
                content,
                encrypted_content,
                signature,
                format,
            } => {
                let state = self.reasoning.remove(&index).unwrap_or_default();
                let encrypted = encrypted_content
                    .or(signature)
                    .filter(|value| !value.is_empty());
                // A raw trace may already have arrived as deltas. Infer a
                // dialect only when the blob is the sole representation, so a
                // placeholder next to a raw trace (DeepSeek) is not replayed.
                let has_raw = state.had_raw
                    || !crate::response::content_texts(content.as_deref().unwrap_or_default())
                        .is_empty();
                let (format, encrypted) = match &self.reasoning_format {
                    ReasoningFormat::Disabled => (None, None),
                    ReasoningFormat::Infer => {
                        let format = format
                            .filter(|value| !value.is_empty())
                            .or(state.format)
                            .or_else(|| {
                                (encrypted.is_some() && !has_raw)
                                    .then(|| crate::REASONING_FORMAT.to_owned())
                            });
                        let known = format.as_deref().is_some_and(|format| format != "unknown");
                        (format, encrypted.filter(|_| known))
                    }
                    ReasoningFormat::Fixed(value) => (Some(value.clone()), encrypted),
                };
                if !state.started {
                    events.push(Event::ReasoningStart {
                        id: id.or(state.id).filter(|value| !value.is_empty()),
                    });
                }
                if let Some(format) = format {
                    events.push(Event::ReasoningFormat(format));
                }
                if !state.had_delta {
                    for text in
                        crate::response::content_texts(summary.as_deref().unwrap_or_default())
                    {
                        events.push(Event::ReasoningSummaryDelta(text));
                    }
                    for text in
                        crate::response::content_texts(content.as_deref().unwrap_or_default())
                    {
                        events.push(Event::ReasoningDelta(text));
                    }
                }
                if let Some(signature) = encrypted {
                    events.push(Event::ReasoningSignature(signature));
                }
                events.push(Event::ReasoningEnd);
            }
            OutputItem::Message { .. } | OutputItem::Other => {}
        }
    }

    fn mark_reasoning_delta(&mut self, index: Option<usize>) {
        if let Some(index) = index {
            self.reasoning.entry(index).or_default().had_delta = true;
        }
    }

    fn finish_tool_call(
        &mut self,
        index: usize,
        call_id: Option<String>,
        name: Option<String>,
        arguments: Option<String>,
        events: &mut Vec<Event>,
    ) {
        let state = self.tool_calls.entry(index).or_default();
        if state.stopped {
            return;
        }
        if let Some(call_id) = call_id.filter(|value| !value.is_empty()) {
            state.id = call_id;
        }
        if let Some(name) = name.filter(|value| !value.is_empty()) {
            state.name = name;
        }
        if let Some(arguments) = arguments
            && !arguments.is_empty()
        {
            state.arguments = arguments;
        }

        state.stopped = true;
        let id = state.id.clone();
        let name = state.name.clone();
        let arguments = if state.arguments.is_empty() {
            "{}".to_owned()
        } else {
            state.arguments.clone()
        };

        if !state.started {
            state.started = true;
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

/// Turn SSE data payloads into neutral events under a reasoning policy.
pub fn event_stream<S>(
    data: S,
    reasoning_format: ReasoningFormat,
) -> impl Stream<Item = Result<Event, UpstreamError>> + Send
where
    S: Stream<Item = Result<String, UpstreamError>> + Send + 'static,
{
    stream::unfold(
        (
            Box::pin(data),
            ResponsesStreamDecoder::new_with(reasoning_format),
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
    response: Option<ResponseEnvelope>,
    #[serde(default)]
    output_index: Option<usize>,
    #[serde(default)]
    item: Option<OutputItem>,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    param: Option<String>,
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
