//! Assembles neutral events into OpenResponses streaming events.

use std::collections::{BTreeMap, VecDeque};

use futures_util::{Stream, StreamExt, stream};
use respondi_ir::{Event, Finish, Usage};
use respondi_protocol::{
    ContentPart, CreateResponseBody, Error, ErrorPayload, EventSequencer, FunctionCallStatus,
    IncompleteDetails, ItemField, MessageRole, MessageStatus, ResponseBuilder, ResponseResource,
    ResponseStatus, StreamingEvent, Usage as ProtocolUsage,
};

use crate::catalog::{Pricing, usage_cost_usd};
use crate::error::UpstreamError;
use crate::ids;
use crate::upstream::EventStream;

/// Turns a neutral event stream into the OpenResponses event sequence.
pub struct Assembler {
    response_id: String,
    model: String,
    created_at: i64,
    request: CreateResponseBody,
    sequencer: EventSequencer,
    items: Vec<ItemField>,
    reasoning: Option<ReasoningState>,
    message: Option<MessageState>,
    tool_calls: BTreeMap<usize, ToolState>,
    usage: Option<Usage>,
    pricing: Option<Pricing>,
    finish: Option<Finish>,
    terminal: bool,
    /// The static dialect of the upstream producing this stream, if it has
    /// one. Used as a fallback; a per-item `Event::ReasoningFormat` wins.
    reasoning_format: Option<&'static str>,
}

struct ReasoningState {
    output_index: u32,
    item_id: String,
    text: String,
    content_started: bool,
    summary: String,
    summary_started: bool,
    signature: Option<String>,
    /// The dialect the upstream reported for this item, if any; the adapter's
    /// static format is only a fallback.
    format: Option<String>,
}

struct MessageState {
    output_index: u32,
    item_id: String,
    text: String,
}

struct ToolState {
    output_index: u32,
    item_id: String,
    call_id: String,
    name: String,
    arguments: String,
}

enum OpenItem {
    Reasoning,
    Message,
    ToolCall(usize),
}

impl Assembler {
    /// Create an assembler for one response.
    pub fn new(
        response_id: impl Into<String>,
        model: impl Into<String>,
        created_at: i64,
        request: CreateResponseBody,
        pricing: Option<Pricing>,
        reasoning_format: Option<&'static str>,
    ) -> Self {
        Self {
            response_id: response_id.into(),
            model: model.into(),
            created_at,
            request,
            sequencer: EventSequencer::new(),
            items: Vec::new(),
            reasoning: None,
            message: None,
            tool_calls: BTreeMap::new(),
            usage: None,
            pricing,
            finish: None,
            terminal: false,
            reasoning_format,
        }
    }

    /// Emit the initial `response.created` and `response.in_progress` events.
    pub fn start(&mut self) -> Vec<StreamingEvent> {
        let snapshot = self.in_progress_snapshot();
        vec![
            self.emit(StreamingEvent::ResponseCreated {
                sequence_number: 0,
                response: Box::new(snapshot.clone()),
            }),
            self.emit(StreamingEvent::ResponseInProgress {
                sequence_number: 0,
                response: Box::new(snapshot),
            }),
        ]
    }

    /// Handle one neutral upstream event.
    pub fn on_event(&mut self, event: Event) -> Vec<StreamingEvent> {
        if self.terminal {
            return Vec::new();
        }

        match event {
            Event::Start => Vec::new(),
            Event::ReasoningStart { id } => self.on_reasoning_start(id),
            Event::ReasoningFormat(format) => self.on_reasoning_format(format),
            Event::ReasoningDelta(text) => self.on_reasoning_delta(text),
            Event::ReasoningSummaryDelta(text) => self.on_reasoning_summary_delta(text),
            Event::ReasoningSignature(signature) => self.on_reasoning_signature(signature),
            Event::ReasoningEnd => self.close_reasoning(),
            Event::TextDelta(text) => self.on_text_delta(text),
            Event::ToolCallStart { index, id, name } => self.on_tool_start(index, id, name),
            Event::ToolCallDelta { index, arguments } => self.on_tool_delta(index, arguments),
            Event::ToolCallEnd {
                index,
                call_id,
                name,
                arguments,
            } => self.on_tool_end(index, call_id, name, arguments),
            Event::Usage(usage) => {
                self.usage = Some(usage);
                Vec::new()
            }
            Event::Finish(finish) => self.finish_with(finish),
            Event::Error { code, message } => self.fail_with(
                code.unwrap_or_else(|| "server_error".to_owned()),
                message,
                None,
            ),
        }
    }

    /// Finish the stream when the upstream ended without a finish event.
    pub fn finish(&mut self) -> Vec<StreamingEvent> {
        let finish = self.finish.clone().unwrap_or(Finish::Stop);
        self.finish_with(finish)
    }

    /// Fail the stream with an upstream error.
    pub fn fail(&mut self, error: &UpstreamError) -> Vec<StreamingEvent> {
        self.fail_with(
            error.code().to_owned(),
            error.client_message(),
            error.param().map(str::to_owned),
        )
    }

    fn on_reasoning_start(&mut self, id: Option<String>) -> Vec<StreamingEvent> {
        self.ensure_reasoning_item(id)
    }

    fn on_reasoning_format(&mut self, format: String) -> Vec<StreamingEvent> {
        if format.is_empty() {
            return Vec::new();
        }

        let events = self.ensure_reasoning_item(None);
        if let Some(state) = self.reasoning.as_mut() {
            state.format = Some(format);
        }
        events
    }

    fn on_reasoning_delta(&mut self, text: String) -> Vec<StreamingEvent> {
        if text.is_empty() {
            return Vec::new();
        }

        let mut events = self.ensure_reasoning_item(None);
        if !self
            .reasoning
            .as_ref()
            .expect("reasoning state")
            .content_started
        {
            let (item_id, output_index) = {
                let state = self.reasoning.as_mut().expect("reasoning state");
                state.content_started = true;
                (state.item_id.clone(), state.output_index)
            };
            events.push(self.emit(StreamingEvent::ContentPartAdded {
                sequence_number: 0,
                item_id,
                output_index,
                content_index: 0,
                part: ContentPart::ReasoningText {
                    text: String::new(),
                },
            }));
        }

        let (item_id, output_index) = {
            let state = self.reasoning.as_mut().expect("reasoning state");
            state.text.push_str(&text);
            (state.item_id.clone(), state.output_index)
        };
        events.push(self.emit(StreamingEvent::ReasoningDelta {
            sequence_number: 0,
            item_id,
            output_index,
            content_index: 0,
            delta: text,
            obfuscation: None,
        }));

        events
    }

    fn on_reasoning_summary_delta(&mut self, text: String) -> Vec<StreamingEvent> {
        if text.is_empty() {
            return Vec::new();
        }

        let mut events = self.ensure_reasoning_item(None);
        if !self
            .reasoning
            .as_ref()
            .expect("reasoning state")
            .summary_started
        {
            let (item_id, output_index) = {
                let state = self.reasoning.as_mut().expect("reasoning state");
                state.summary_started = true;
                (state.item_id.clone(), state.output_index)
            };
            events.push(self.emit(StreamingEvent::ReasoningSummaryPartAdded {
                sequence_number: 0,
                item_id,
                output_index,
                summary_index: 0,
                part: ContentPart::SummaryText {
                    text: String::new(),
                },
            }));
        }

        let (item_id, output_index) = {
            let state = self.reasoning.as_mut().expect("reasoning state");
            state.summary.push_str(&text);
            (state.item_id.clone(), state.output_index)
        };
        events.push(self.emit(StreamingEvent::ReasoningSummaryDelta {
            sequence_number: 0,
            item_id,
            output_index,
            summary_index: 0,
            delta: text,
            obfuscation: None,
        }));

        events
    }

    fn on_reasoning_signature(&mut self, signature: String) -> Vec<StreamingEvent> {
        if signature.is_empty() {
            return Vec::new();
        }

        let events = self.ensure_reasoning_item(None);
        if let Some(state) = self.reasoning.as_mut() {
            state.signature = Some(signature);
        }
        events
    }

    fn ensure_reasoning_item(&mut self, id: Option<String>) -> Vec<StreamingEvent> {
        if self.reasoning.is_some() {
            return Vec::new();
        }

        let output_index = self.next_output_index();
        let item_id = id
            .filter(|id| !id.is_empty())
            .unwrap_or_else(ids::reasoning_id);
        let format = self.reasoning_format.map(str::to_owned);
        let item = ItemField::Reasoning {
            id: item_id.clone(),
            content: None,
            summary: Vec::new(),
            encrypted_content: None,
            format: format.clone(),
            model: Some(self.model.clone()),
        };
        self.items.push(item.clone());
        self.reasoning = Some(ReasoningState {
            output_index,
            item_id,
            text: String::new(),
            content_started: false,
            summary: String::new(),
            summary_started: false,
            signature: None,
            format,
        });

        vec![self.emit(StreamingEvent::OutputItemAdded {
            sequence_number: 0,
            output_index,
            item: Some(Box::new(item)),
        })]
    }

    fn on_text_delta(&mut self, text: String) -> Vec<StreamingEvent> {
        if text.is_empty() {
            return Vec::new();
        }

        let mut events = Vec::new();
        if self.message.is_none() {
            let output_index = self.next_output_index();
            let item_id = ids::message_id();
            let item = ItemField::Message {
                id: item_id.clone(),
                status: MessageStatus::InProgress,
                role: MessageRole::Assistant,
                content: Vec::new(),
                phase: None,
            };
            self.items.push(item.clone());
            events.push(self.emit(StreamingEvent::OutputItemAdded {
                sequence_number: 0,
                output_index,
                item: Some(Box::new(item)),
            }));
            events.push(self.emit(StreamingEvent::ContentPartAdded {
                sequence_number: 0,
                item_id: item_id.clone(),
                output_index,
                content_index: 0,
                part: ContentPart::OutputText {
                    text: String::new(),
                    annotations: Vec::new(),
                    logprobs: None,
                },
            }));
            self.message = Some(MessageState {
                output_index,
                item_id,
                text: String::new(),
            });
        }

        let (item_id, output_index) = {
            let state = self.message.as_mut().expect("message state");
            state.text.push_str(&text);
            (state.item_id.clone(), state.output_index)
        };
        events.push(self.emit(StreamingEvent::OutputTextDelta {
            sequence_number: 0,
            item_id,
            output_index,
            content_index: 0,
            delta: text,
            logprobs: None,
            obfuscation: None,
        }));

        events
    }

    fn on_tool_start(&mut self, index: usize, id: String, name: String) -> Vec<StreamingEvent> {
        if self.tool_calls.contains_key(&index) {
            return Vec::new();
        }

        let output_index = self.next_output_index();
        let item_id = ids::function_call_id();
        let item = ItemField::FunctionCall {
            id: item_id.clone(),
            call_id: id.clone(),
            name: name.clone(),
            arguments: String::new(),
            status: FunctionCallStatus::InProgress,
        };
        self.items.push(item.clone());
        self.tool_calls.insert(
            index,
            ToolState {
                output_index,
                item_id,
                call_id: id,
                name,
                arguments: String::new(),
            },
        );

        vec![self.emit(StreamingEvent::OutputItemAdded {
            sequence_number: 0,
            output_index,
            item: Some(Box::new(item)),
        })]
    }

    fn on_tool_delta(&mut self, index: usize, arguments: String) -> Vec<StreamingEvent> {
        let Some(state) = self.tool_calls.get_mut(&index) else {
            return Vec::new();
        };
        state.arguments.push_str(&arguments);
        let item_id = state.item_id.clone();
        let output_index = state.output_index;

        vec![self.emit(StreamingEvent::FunctionCallArgumentsDelta {
            sequence_number: 0,
            item_id,
            output_index,
            delta: arguments,
            obfuscation: None,
        })]
    }

    fn on_tool_end(
        &mut self,
        index: usize,
        call_id: String,
        name: String,
        arguments: String,
    ) -> Vec<StreamingEvent> {
        let mut events = Vec::new();
        if !self.tool_calls.contains_key(&index) {
            events.extend(self.on_tool_start(index, call_id.clone(), name.clone()));
        }

        let Some(state) = self.tool_calls.remove(&index) else {
            return events;
        };
        let call_id = if call_id.is_empty() {
            state.call_id
        } else {
            call_id
        };
        let name = if name.is_empty() { state.name } else { name };
        let arguments = if arguments.is_empty() {
            state.arguments
        } else {
            arguments
        };

        events.push(self.emit(StreamingEvent::FunctionCallArgumentsDone {
            sequence_number: 0,
            item_id: state.item_id.clone(),
            output_index: state.output_index,
            arguments: arguments.clone(),
        }));
        let item = ItemField::FunctionCall {
            id: state.item_id,
            call_id,
            name,
            arguments,
            status: FunctionCallStatus::Completed,
        };
        self.items[state.output_index as usize] = item.clone();
        events.push(self.emit(StreamingEvent::OutputItemDone {
            sequence_number: 0,
            output_index: state.output_index,
            item: Some(Box::new(item)),
        }));

        events
    }

    fn finish_with(&mut self, finish: Finish) -> Vec<StreamingEvent> {
        if self.terminal {
            return Vec::new();
        }
        self.terminal = true;
        self.finish = Some(finish.clone());

        let mut events = self.close_open_items();
        let terminal = self.terminal_event(&finish);
        events.push(self.emit(terminal));
        events
    }

    fn fail_with(
        &mut self,
        code: String,
        message: String,
        param: Option<String>,
    ) -> Vec<StreamingEvent> {
        if self.terminal {
            return Vec::new();
        }
        self.terminal = true;
        self.mark_open_incomplete();

        let mut events = vec![self.emit(StreamingEvent::Error {
            sequence_number: 0,
            error: ErrorPayload::new(
                error_type(&code),
                Some(code.clone()),
                message.clone(),
                param,
            ),
        })];
        let response = self.failed_snapshot(code, message);
        events.push(self.emit(StreamingEvent::ResponseFailed {
            sequence_number: 0,
            response: Box::new(response),
        }));

        events
    }

    fn close_open_items(&mut self) -> Vec<StreamingEvent> {
        let mut open = Vec::new();
        if let Some(state) = &self.reasoning {
            open.push((state.output_index, OpenItem::Reasoning));
        }
        if let Some(state) = &self.message {
            open.push((state.output_index, OpenItem::Message));
        }
        for (index, state) in &self.tool_calls {
            open.push((state.output_index, OpenItem::ToolCall(*index)));
        }
        open.sort_by_key(|(index, _)| *index);

        let mut events = Vec::new();
        for (_, item) in open {
            match item {
                OpenItem::Reasoning => events.extend(self.close_reasoning()),
                OpenItem::Message => events.extend(self.close_message()),
                OpenItem::ToolCall(index) => events.extend(self.close_tool_call(index)),
            }
        }
        events
    }

    fn close_reasoning(&mut self) -> Vec<StreamingEvent> {
        let Some(state) = self.reasoning.take() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if state.summary_started {
            events.push(self.emit(StreamingEvent::ReasoningSummaryDone {
                sequence_number: 0,
                item_id: state.item_id.clone(),
                output_index: state.output_index,
                summary_index: 0,
                text: state.summary.clone(),
            }));
            events.push(self.emit(StreamingEvent::ReasoningSummaryPartDone {
                sequence_number: 0,
                item_id: state.item_id.clone(),
                output_index: state.output_index,
                summary_index: 0,
                part: ContentPart::SummaryText {
                    text: state.summary.clone(),
                },
            }));
        }
        if state.content_started {
            events.push(self.emit(StreamingEvent::ReasoningDone {
                sequence_number: 0,
                item_id: state.item_id.clone(),
                output_index: state.output_index,
                content_index: 0,
                text: state.text.clone(),
            }));
            events.push(self.emit(StreamingEvent::ContentPartDone {
                sequence_number: 0,
                item_id: state.item_id.clone(),
                output_index: state.output_index,
                content_index: 0,
                part: ContentPart::ReasoningText {
                    text: state.text.clone(),
                },
            }));
        }

        let summary = if state.summary_started {
            vec![ContentPart::SummaryText {
                text: state.summary,
            }]
        } else {
            Vec::new()
        };
        let item = ItemField::Reasoning {
            id: state.item_id,
            content: state
                .content_started
                .then(|| vec![ContentPart::ReasoningText { text: state.text }]),
            summary,
            encrypted_content: state.signature,
            format: state.format,
            model: Some(self.model.clone()),
        };
        self.items[state.output_index as usize] = item.clone();
        events.push(self.emit(StreamingEvent::OutputItemDone {
            sequence_number: 0,
            output_index: state.output_index,
            item: Some(Box::new(item)),
        }));
        events
    }

    fn close_message(&mut self) -> Vec<StreamingEvent> {
        let Some(state) = self.message.take() else {
            return Vec::new();
        };
        let text = state.text;
        let mut events = vec![
            self.emit(StreamingEvent::OutputTextDone {
                sequence_number: 0,
                item_id: state.item_id.clone(),
                output_index: state.output_index,
                content_index: 0,
                text: text.clone(),
                logprobs: None,
            }),
            self.emit(StreamingEvent::ContentPartDone {
                sequence_number: 0,
                item_id: state.item_id.clone(),
                output_index: state.output_index,
                content_index: 0,
                part: ContentPart::OutputText {
                    text: text.clone(),
                    annotations: Vec::new(),
                    logprobs: None,
                },
            }),
        ];
        let item = ItemField::Message {
            id: state.item_id,
            status: MessageStatus::Completed,
            role: MessageRole::Assistant,
            content: vec![ContentPart::OutputText {
                text,
                annotations: Vec::new(),
                logprobs: None,
            }],
            phase: None,
        };
        self.items[state.output_index as usize] = item.clone();
        events.push(self.emit(StreamingEvent::OutputItemDone {
            sequence_number: 0,
            output_index: state.output_index,
            item: Some(Box::new(item)),
        }));
        events
    }

    fn close_tool_call(&mut self, index: usize) -> Vec<StreamingEvent> {
        let Some(state) = self.tool_calls.remove(&index) else {
            return Vec::new();
        };
        let arguments = state.arguments;
        let mut events = vec![self.emit(StreamingEvent::FunctionCallArgumentsDone {
            sequence_number: 0,
            item_id: state.item_id.clone(),
            output_index: state.output_index,
            arguments: arguments.clone(),
        })];
        let item = ItemField::FunctionCall {
            id: state.item_id,
            call_id: state.call_id,
            name: state.name,
            arguments,
            status: FunctionCallStatus::Completed,
        };
        self.items[state.output_index as usize] = item.clone();
        events.push(self.emit(StreamingEvent::OutputItemDone {
            sequence_number: 0,
            output_index: state.output_index,
            item: Some(Box::new(item)),
        }));
        events
    }

    fn mark_open_incomplete(&mut self) {
        if let Some(state) = self.reasoning.take() {
            let summary = if state.summary_started {
                vec![ContentPart::SummaryText {
                    text: state.summary,
                }]
            } else {
                Vec::new()
            };
            let item = ItemField::Reasoning {
                id: state.item_id,
                content: state
                    .content_started
                    .then(|| vec![ContentPart::ReasoningText { text: state.text }]),
                summary,
                encrypted_content: state.signature,
                format: state.format,
                model: Some(self.model.clone()),
            };
            self.items[state.output_index as usize] = item;
        }
        if let Some(state) = self.message.take() {
            let item = ItemField::Message {
                id: state.item_id,
                status: MessageStatus::Incomplete,
                role: MessageRole::Assistant,
                content: vec![ContentPart::OutputText {
                    text: state.text,
                    annotations: Vec::new(),
                    logprobs: None,
                }],
                phase: None,
            };
            self.items[state.output_index as usize] = item;
        }
        for (_, state) in std::mem::take(&mut self.tool_calls) {
            let item = ItemField::FunctionCall {
                id: state.item_id,
                call_id: state.call_id,
                name: state.name,
                arguments: state.arguments,
                status: FunctionCallStatus::Incomplete,
            };
            self.items[state.output_index as usize] = item;
        }
    }

    fn terminal_event(&self, finish: &Finish) -> StreamingEvent {
        let (status, details) = match finish {
            Finish::Stop | Finish::ToolCalls => (ResponseStatus::Completed, None),
            Finish::Length => (
                ResponseStatus::Incomplete,
                Some(IncompleteDetails::max_output_tokens()),
            ),
            Finish::ContentFilter => (
                ResponseStatus::Incomplete,
                Some(IncompleteDetails::content_filter()),
            ),
            Finish::Other(reason) => (
                ResponseStatus::Incomplete,
                Some(IncompleteDetails::native(reason.clone())),
            ),
        };

        let builder = self.terminal_builder();
        let response = match status {
            ResponseStatus::Completed => builder.completed(),
            ResponseStatus::Incomplete => builder.incomplete(details.expect("incomplete details")),
            _ => unreachable!("terminal status is completed or incomplete"),
        }
        .build();

        match status {
            ResponseStatus::Completed => StreamingEvent::ResponseCompleted {
                sequence_number: 0,
                response: Box::new(response),
            },
            ResponseStatus::Incomplete => StreamingEvent::ResponseIncomplete {
                sequence_number: 0,
                response: Box::new(response),
            },
            _ => unreachable!("terminal status is completed or incomplete"),
        }
    }

    fn failed_snapshot(&self, code: String, message: String) -> ResponseResource {
        self.terminal_builder()
            .failed(Error { code, message })
            .build()
    }

    fn terminal_builder(&self) -> ResponseBuilder {
        let builder = ResponseBuilder::from_request(
            self.response_id.clone(),
            self.model.clone(),
            &self.request,
        )
        .created_at(self.created_at)
        .output(self.items.clone());

        match &self.usage {
            Some(usage) => {
                let mut protocol = protocol_usage(usage);
                protocol.cost_usd = self
                    .pricing
                    .as_ref()
                    .and_then(|pricing| usage_cost_usd(usage, pricing));
                builder.usage(protocol)
            }
            None => builder,
        }
    }

    fn in_progress_snapshot(&self) -> ResponseResource {
        ResponseBuilder::from_request(self.response_id.clone(), self.model.clone(), &self.request)
            .created_at(self.created_at)
            .output(self.items.clone())
            .build()
    }

    fn next_output_index(&self) -> u32 {
        self.items.len() as u32
    }

    fn emit(&mut self, event: StreamingEvent) -> StreamingEvent {
        self.sequencer.assign(event)
    }
}

fn error_type(code: &str) -> &'static str {
    match code {
        "invalid_request" => "invalid_request_error",
        "authentication_error" => "authentication_error",
        "permission_denied" => "permission_error",
        "not_found" => "not_found_error",
        "too_many_requests" => "too_many_requests_error",
        _ => "server_error",
    }
}

fn protocol_usage(usage: &Usage) -> ProtocolUsage {
    ProtocolUsage {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        total_tokens: usage.total_tokens,
        input_tokens_details: respondi_protocol::InputTokensDetails {
            cached_tokens: usage.cached_tokens,
        },
        output_tokens_details: respondi_protocol::OutputTokensDetails {
            reasoning_tokens: usage.reasoning_tokens,
        },
        cost_usd: None,
    }
}

/// Drive an assembler over a neutral event stream.
pub fn assemble(
    events: EventStream,
    response_id: impl Into<String>,
    model: impl Into<String>,
    created_at: i64,
    request: CreateResponseBody,
    pricing: Option<Pricing>,
    reasoning_format: Option<&'static str>,
) -> impl Stream<Item = StreamingEvent> + Send {
    let mut assembler = Assembler::new(
        response_id,
        model,
        created_at,
        request,
        pricing,
        reasoning_format,
    );
    let initial = assembler.start();

    stream::unfold(
        (events, assembler, VecDeque::from(initial), false),
        |(mut events, mut assembler, mut queue, mut done)| async move {
            loop {
                if let Some(event) = queue.pop_front() {
                    return Some((event, (events, assembler, queue, done)));
                }
                if done {
                    return None;
                }
                match events.next().await {
                    Some(Ok(event)) => queue.extend(assembler.on_event(event)),
                    Some(Err(error)) => {
                        queue.extend(assembler.fail(&error));
                        done = true;
                    }
                    None => {
                        queue.extend(assembler.finish());
                        done = true;
                    }
                }
            }
        },
    )
}
