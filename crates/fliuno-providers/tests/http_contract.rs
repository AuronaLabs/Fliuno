//! Loopback fixtures test wire requests and a complete kernel/tool round trip.
//! They never use environment credentials or contact a real model service.
use fliuno_core::{
    CancellationToken, DemoProvider, Kernel, ModelDecision, ModelError, ModelProvider,
    ModelStreamEvent,
};
use fliuno_protocol::{ApprovalDecision, Message, Session, Task, TaskStatus};
use fliuno_providers::{AnthropicProvider, GeminiProvider, ModelContextBudget, OpenAiProvider};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

#[path = "../../fliuno-mcp/tests/support/http.rs"]
mod wire;

fn read_request(stream: &mut TcpStream) -> (String, Value) {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().unwrap();
        }
        headers.push_str(&line);
    }
    assert!(length < 1024 * 1024);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (headers, value)
}

fn fixture(responses: Vec<(u16, Value)>) -> (String, thread::JoinHandle<Vec<(String, Value)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1/", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            requests.push(read_request(&mut stream));
            let body = body.to_string();
            write!(stream,"HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        requests
    });
    (base, handle)
}

fn sse_fixture(body: String) -> (String, thread::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1/", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        write!(stream,"HTTP/1.1 200 Fixture\r\nContent-Type: text/event-stream; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        request
    });
    (base, handle)
}

fn sse_body(events: &[Value]) -> String {
    events
        .iter()
        .map(|event| format!("event: {}\ndata: {}\n\n", event["type"], event))
        .collect()
}

fn fixture_agent_instructions() -> std::borrow::Cow<'static, str> {
    let (task, tools) = prepared_model_step();
    fliuno_core::agent_instructions_for(&task, &tools, false)
}

fn assert_wire_agent_prompt(
    value: &Value,
    expected: &str,
    attempt: u32,
    remaining: u32,
    replies: u32,
) {
    let runtime = value.as_str().unwrap().strip_prefix(expected).unwrap();
    let (time, facts) = runtime
        .strip_prefix("\n\nHost local time: ")
        .and_then(|value| value.split_once(". "))
        .expect("runtime metadata follows the static prompt");
    assert_eq!(time.len(), 25, "{time}");
    assert_eq!(&time[10..11], "T", "{time}");
    assert!(matches!(time.as_bytes()[19], b'+' | b'-'), "{time}");
    assert_eq!(
        facts,
        format!(
            "Model attempt {attempt:02}/08; further attempts: {remaining:02}; recorded tool replies in this task: {replies:02}."
        )
    );
}

fn prepared_model_step() -> (Task, Vec<fliuno_core::ToolSpec>) {
    let mut kernel = Kernel::in_memory(Box::new(DemoProvider)).unwrap();
    let workspace = kernel
        .open_workspace(std::env::current_dir().unwrap().to_str().unwrap())
        .unwrap();
    let session = kernel.create_session(&workspace.id).unwrap();
    let (task, _) = kernel
        .create_task_with_key(&session.id, "stream fixture", None)
        .unwrap();
    let fliuno_core::PreparedModelStep::Ready { task, tools } =
        kernel.prepare_model_step(&task.id).unwrap()
    else {
        panic!("fixture task did not prepare a model step");
    };
    (task, tools)
}

#[test]
fn openai_streams_text_and_commits_only_the_completed_response() {
    let events = vec![
        json!({"type":"response.output_text.delta","delta":"Hel"}),
        json!({"type":"response.output_text.delta","delta":"lo"}),
        json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"Hello"}]}],"usage":{"input_tokens":12,"output_tokens":4,"input_tokens_details":{"cached_tokens":13},"output_tokens_details":{"reasoning_tokens":3}}}}),
    ];
    let (base, handle) = sse_fixture(sse_body(&events));
    let provider = OpenAiProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    let (task, tools) = prepared_model_step();
    let mut updates = Vec::new();
    let turn = provider
        .next_with_progress(&task, &tools, &CancellationToken::new(), &mut |event| {
            updates.push(event)
        })
        .unwrap();
    assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "Hello"));
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (12, 4));
    assert_eq!(usage.cached_input_tokens, None);
    assert_eq!(usage.reasoning_output_tokens, Some(3));
    assert_eq!(
        updates,
        vec![
            ModelStreamEvent::TextDelta("Hel".into()),
            ModelStreamEvent::TextDelta("lo".into()),
        ]
    );
    let (headers, body) = handle.join().unwrap();
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("accept: text/event-stream")
    );
    assert_eq!(body["stream"], true);
}

#[test]
fn pre_dispatch_rejection_and_cancellation_never_open_a_provider_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}/v1/", listener.local_addr().unwrap());
    let provider = OpenAiProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    let (mut task, tools) = prepared_model_step();
    task.messages.push(Message::ProviderReplay {
        provider: "anthropic".into(),
        data: json!([]),
    });
    let rejected = provider
        .next_classified(&task, &tools, &CancellationToken::new())
        .err()
        .unwrap();
    assert!(matches!(rejected, ModelError::NotDispatched(_)));
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );

    task.messages.pop();
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let cancelled = provider
        .next_classified(&task, &tools, &cancellation)
        .err()
        .unwrap();
    assert_eq!(cancelled, ModelError::CancelledBeforeDispatch);
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
}

#[test]
fn configured_budget_counts_the_complete_request_before_opening_a_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}/v1/", listener.local_addr().unwrap());
    let budget = ModelContextBudget::new(4096, 512).unwrap();
    let openai = OpenAiProvider::new(&base, "fixture-key", "model")
        .unwrap()
        .with_context_budget(budget);
    let anthropic = AnthropicProvider::new(&base, "fixture-key", "model")
        .unwrap()
        .with_context_budget(budget);
    let (task, _) = prepared_model_step();
    // Small user input, oversized tool schema. A history-only or text-only
    // budget would still send this request.
    let tools = [fliuno_core::ToolSpec {
        name: "fixture_tool".into(),
        description: "Fixture tool".into(),
        effect: fliuno_core::ToolEffect::ArtifactWrite,
        input_schema: json!({"type":"object","description":"\u{754c}".repeat(1600)}),
    }];
    let gemini = GeminiProvider::new(&base, "fixture-key", "model")
        .unwrap()
        .with_context_budget(budget)
        .unwrap();
    for provider in [&openai as &dyn ModelProvider, &anthropic, &gemini] {
        for streaming in [false, true] {
            let cancellation = CancellationToken::new();
            let result = if streaming {
                provider.next_with_progress_classified(&task, &tools, &cancellation, &mut |_| {})
            } else {
                provider.next_classified(&task, &tools, &cancellation)
            };
            assert!(matches!(result, Err(ModelError::InputBudgetExceeded(error))
                if error.report.as_ref().is_some_and(|report| report.kind == fliuno_protocol::ModelBudgetLimit::LocalJsonBytes
                    && report.limit == 3584 && report.observed > report.limit && report.observed_is_lower_bound)));
        }
    }
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
}

#[test]
fn budgeted_calls_send_the_reserved_output_limit_to_both_providers() {
    let (base, peer) = fixture(vec![
        (
            200,
            json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"OpenAI"}]}]}),
        ),
        (
            200,
            json!({"stop_reason":"end_turn","content":[{"type":"text","text":"Anthropic"}]}),
        ),
    ]);
    let (task, tools) = prepared_model_step();
    let budget = ModelContextBudget::new(16_384, 512).unwrap();
    let openai = OpenAiProvider::new(&base, "fixture-key", "model")
        .unwrap()
        .with_context_budget(budget);
    let anthropic = AnthropicProvider::new(&base, "fixture-key", "model")
        .unwrap()
        .with_context_budget(budget);
    let cancellation = CancellationToken::new();
    let turn = openai
        .next_classified(&task, &tools, &cancellation)
        .unwrap();
    assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "OpenAI"));
    let turn = anthropic
        .next_with_progress_classified(&task, &tools, &cancellation, &mut |_| {})
        .unwrap();
    assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "Anthropic"));
    let requests = peer.join().unwrap();
    assert_eq!(requests[0].1["max_output_tokens"], 512);
    assert_eq!(requests[1].1["max_tokens"], 512);
    assert_eq!(requests[1].1["stream"], true);
}

#[test]
fn provider_counts_the_same_input_and_allows_the_exact_limit() {
    for (route, count_route, fields, output_field, result) in [
        (
            "/v1/responses",
            "/v1/responses/input_tokens",
            [
                "model",
                "input",
                "instructions",
                "tools",
                "parallel_tool_calls",
            ],
            "max_output_tokens",
            json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"done"}]}]}),
        ),
        (
            "/v1/messages",
            "/v1/messages/count_tokens",
            ["model", "messages", "system", "tools", "tool_choice"],
            "max_tokens",
            json!({"stop_reason":"end_turn","content":[{"type":"text","text":"done"}]}),
        ),
    ] {
        let peer = wire::Fixture::start(move |request| match request.path.as_str() {
            path if path == count_route => wire::Response::json(200, json!({"input_tokens":128})),
            path if path == route => wire::Response::json(200, result.clone()),
            other => panic!("unexpected provider route {other}"),
        });
        let (task, tools) = prepared_model_step();
        // The full wire request is much larger than 128 JSON bytes, so this
        // also distinguishes provider mode from the local estimate.
        let budget = ModelContextBudget::new(160, 32)
            .unwrap()
            .with_provider_count();
        let base = peer.url("/v1/");
        let provider: Box<dyn ModelProvider> = if route.ends_with("responses") {
            Box::new(
                OpenAiProvider::new(&base, "fixture-key", "model")
                    .unwrap()
                    .with_context_budget(budget),
            )
        } else {
            Box::new(
                AnthropicProvider::new(&base, "fixture-key", "model")
                    .unwrap()
                    .with_context_budget(budget),
            )
        };
        let turn = provider
            .next_with_progress_classified(&task, &tools, &CancellationToken::new(), &mut |_| {})
            .unwrap();
        assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "done"));
        let preflight = turn.preflight.unwrap();
        assert_eq!(preflight.estimated_input_tokens, 128);
        assert_eq!(preflight.model, "model");
        assert_eq!(preflight.safety_margin_tokens, 0);
        let requests = peer.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].path, count_route);
        assert_eq!(requests[1].path, route);
        let count = &requests[0].body;
        let generation = &requests[1].body;
        assert_eq!(count.as_object().unwrap().len(), fields.len());
        for key in fields {
            assert_eq!(&count[key], &generation[key], "{key}");
        }
        assert_eq!(generation[output_field], 32);
        assert_eq!(generation["stream"], true);
    }
}

#[test]
fn provider_count_failure_or_overflow_never_dispatches_generation() {
    for (status, value, diagnostic) in [
        (
            200,
            json!({"input_tokens":129}),
            "exceeds the configured context budget",
        ),
        (200, json!({"input_tokens":-1}), "count unavailable"),
        (
            200,
            json!({"input_tokens":128,"metadata":"x".repeat(18_000)}),
            "count unavailable",
        ),
        (
            503,
            json!({"error":"private-provider-error"}),
            "count unavailable",
        ),
    ] {
        let peer = wire::Fixture::start(move |request| {
            assert_eq!(request.path, "/v1/responses/input_tokens");
            wire::Response::json(status, value.clone())
        });
        let (task, tools) = prepared_model_step();
        let provider = OpenAiProvider::new(&peer.url("/v1/"), "fixture-key", "model")
            .unwrap()
            .with_context_budget(
                ModelContextBudget::new(160, 32)
                    .unwrap()
                    .with_provider_count(),
            );
        let result = provider.next_classified(&task, &tools, &CancellationToken::new());
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("oversized input unexpectedly reached generation"),
        };
        assert!(error.to_string().contains(diagnostic));
        assert!(!error.to_string().contains("private-provider-error"));
        if diagnostic == "exceeds the configured context budget" {
            assert!(matches!(error, ModelError::InputBudgetExceeded(_)));
        } else {
            assert!(matches!(error, ModelError::NotDispatched(_)));
        }
        assert_eq!(peer.requests().len(), 1);
    }
}

#[test]
fn gemini_provider_count_uses_google_projection_before_interactions_generation() {
    let peer = wire::Fixture::start(|request| match request.path.as_str() {
        "/v1/models/fixture-model:countTokens" => {
            assert_eq!(request.headers["x-goog-api-key"], "fixture-key");
            assert_eq!(
                request.body["generateContentRequest"]["model"],
                "models/fixture-model"
            );
            assert_wire_agent_prompt(
                &request.body["generateContentRequest"]["systemInstruction"]["parts"][0]["text"],
                &fixture_agent_instructions(),
                1,
                7,
                0,
            );
            assert_eq!(
                request.body["generateContentRequest"]["tools"][0]["functionDeclarations"][0]["name"],
                "artifact_create"
            );
            assert_eq!(
                request.body["generateContentRequest"]["contents"][0]["role"],
                "user"
            );
            wire::Response::json(200, json!({"totalTokens":100}))
        }
        "/v1/interactions" => {
            assert_eq!(request.body["generation_config"]["max_output_tokens"], 32);
            wire::Response::json(
                200,
                json!({"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"done"}]}],
                    "usage":{"total_input_tokens":100,"total_output_tokens":4}}),
            )
        }
        path => panic!("unexpected Gemini route {path}"),
    });
    let (task, tools) = prepared_model_step();
    let budget = ModelContextBudget::new(160, 32)
        .unwrap()
        .with_provider_count();
    let provider = GeminiProvider::new(&peer.url("/v1/"), "fixture-key", "fixture-model")
        .unwrap()
        .with_context_budget(budget)
        .unwrap();
    assert_eq!(
        provider.configured_budget().unwrap(),
        fliuno_protocol::ModelBudget {
            window_tokens: 160,
            max_input_tokens: Some(128),
            max_input_bytes: None,
            max_output_tokens: 32,
            count_mode: fliuno_protocol::ModelInputCountMode::Provider,
            count_coverage: fliuno_protocol::ModelInputCountCoverage::ProviderProjection,
            safety_margin_tokens: 8,
            source: fliuno_protocol::ModelBudgetSource::Configured,
        }
    );
    let turn = provider
        .next_classified(&task, &tools, &CancellationToken::new())
        .unwrap();
    assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "done"));
    let preflight = turn.preflight.unwrap();
    assert_eq!(preflight.provider, "gemini");
    assert_eq!(preflight.model, "fixture-model");
    assert_eq!(preflight.estimated_input_tokens, 100);
    assert_eq!(preflight.safety_margin_tokens, 8);
    let requests = peer.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/v1/models/fixture-model:countTokens");
    assert_eq!(requests[1].path, "/v1/interactions");
}

#[test]
fn gemini_projection_count_plus_margin_rejects_before_generation() {
    let peer = wire::Fixture::start(|request| {
        assert_eq!(request.path, "/v1/models/fixture-model:countTokens");
        wire::Response::json(200, json!({"totalTokens":121}))
    });
    let (task, tools) = prepared_model_step();
    let provider = GeminiProvider::new(&peer.url("/v1/"), "fixture-key", "fixture-model")
        .unwrap()
        .with_context_budget(
            ModelContextBudget::new(160, 32)
                .unwrap()
                .with_provider_count(),
        )
        .unwrap();
    let result = provider.next_classified(&task, &tools, &CancellationToken::new());
    assert!(matches!(result, Err(ModelError::InputBudgetExceeded(error))
        if error.report.as_ref().is_some_and(|report| report.kind == fliuno_protocol::ModelBudgetLimit::ProviderInputTokens
            && report.observed == 121 && !report.observed_is_lower_bound
            && report.budget.is_some_and(|budget| budget.count_coverage == fliuno_protocol::ModelInputCountCoverage::ProviderProjection
                && report.limit == 128 - u64::from(budget.safety_margin_tokens)))));
    assert_eq!(peer.requests().len(), 1);
}

#[test]
fn cancelling_an_in_flight_count_is_known_before_generation() {
    let (entered, received) = std::sync::mpsc::sync_channel(1);
    let peer = wire::Fixture::start(move |request| {
        assert_eq!(request.path, "/v1/messages/count_tokens");
        entered.send(()).unwrap();
        wire::Response::hold()
    });
    let (task, tools) = prepared_model_step();
    let provider = AnthropicProvider::new(&peer.url("/v1/"), "fixture-key", "model")
        .unwrap()
        .with_context_budget(
            ModelContextBudget::new(160, 32)
                .unwrap()
                .with_provider_count(),
        );
    let cancellation = CancellationToken::new();
    let cancel = cancellation.clone();
    let trigger = thread::spawn(move || {
        received.recv_timeout(Duration::from_secs(5)).unwrap();
        cancel.cancel();
    });
    let result = provider.next_classified(&task, &tools, &cancellation);
    trigger.join().unwrap();
    assert!(matches!(result, Err(ModelError::CancelledBeforeDispatch)));
    assert_eq!(peer.requests().len(), 1);
}

#[test]
fn anthropic_rebuilds_signed_tool_blocks_and_clears_text_preview() {
    let events = vec![
        json!({"type":"message_start","message":{"id":"m","content":[],"usage":{"input_tokens":60,"cache_creation_input_tokens":40,"cache_read_input_tokens":20,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"reason"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"call_1","name":"artifact_create","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"title\":\"x\",\"content\":\"y\"}"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{},"usage":{"output_tokens":2}}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":8,"output_tokens_details":{"thinking_tokens":5}}}),
        json!({"type":"message_stop"}),
    ];
    let (base, handle) = sse_fixture(sse_body(&events));
    let provider = AnthropicProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    let (task, tools) = prepared_model_step();
    let mut updates = Vec::new();
    let turn = provider
        .next_with_progress(&task, &tools, &CancellationToken::new(), &mut |event| {
            updates.push(event)
        })
        .unwrap();
    assert!(
        matches!(turn.decision, ModelDecision::Call(call) if call.id == "call_1" && call.arguments == json!({"title":"x","content":"y"}))
    );
    assert_eq!(
        turn.replay.unwrap().data,
        json!([
            {"type":"thinking","thinking":"reason","signature":"sig"},
            {"type":"tool_use","id":"call_1","name":"artifact_create","input":{"title":"x","content":"y"}}
        ])
    );
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (120, 8));
    assert_eq!(usage.cached_input_tokens, Some(20));
    assert_eq!(usage.reasoning_output_tokens, Some(5));
    assert_eq!(updates, vec![ModelStreamEvent::Reset]);
    let (_, body) = handle.join().unwrap();
    assert_eq!(body["stream"], true);
}

#[test]
fn anthropic_json_compatible_endpoint_still_uses_the_complete_response() {
    let (base, handle) = fixture(vec![(
        200,
        json!({"stop_reason":"end_turn","usage":{"input_tokens":34,"output_tokens":8,"cache_read_input_tokens":3},"content":[{"type":"text","text":"Done"}]}),
    )]);
    let provider = AnthropicProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    let (task, tools) = prepared_model_step();
    let mut updates = Vec::new();
    let turn = provider
        .next_with_progress(&task, &tools, &CancellationToken::new(), &mut |event| {
            updates.push(event)
        })
        .unwrap();
    assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "Done"));
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (37, 8));
    assert!(updates.is_empty());
    let requests = handle.join().unwrap();
    assert_eq!(requests[0].1["stream"], true);
}

#[test]
fn incomplete_openai_stream_resets_preview_and_keeps_outcome_unknown() {
    let events = vec![json!({"type":"response.output_text.delta","delta":"partial"})];
    let (base, handle) = sse_fixture(sse_body(&events));
    let provider = OpenAiProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    let (task, tools) = prepared_model_step();
    let mut updates = Vec::new();
    assert!(matches!(
        provider.next_with_progress_classified(
            &task,
            &tools,
            &CancellationToken::new(),
            &mut |event| updates.push(event),
        ),
        Err(ModelError::OutcomeUnknown(_))
    ));
    assert_eq!(
        updates,
        vec![
            ModelStreamEvent::TextDelta("partial".into()),
            ModelStreamEvent::Reset,
        ]
    );
    handle.join().unwrap();
    assert!(task.model_outcome_unknown);
}

fn roundtrip(provider: Box<dyn ModelProvider>) -> (Kernel, Session, Task) {
    let mut kernel = Kernel::in_memory(provider).unwrap();
    let ws = kernel
        .open_workspace(std::env::current_dir().unwrap().to_str().unwrap())
        .unwrap();
    let session = kernel.create_session(&ws.id).unwrap();
    let task = kernel.start_task(&session.id, "Create a report").unwrap();
    assert_eq!(task.status, TaskStatus::WaitingApproval);
    assert!(kernel.list_artifacts(&task.id).unwrap().is_empty());
    let done = kernel
        .respond_approval(
            &task.id,
            &task.pending_approval.unwrap().id,
            ApprovalDecision::AllowOnce,
        )
        .unwrap();
    assert_eq!(done.status, TaskStatus::Completed);
    assert_eq!(
        kernel.list_artifacts(&task.id).unwrap()[0].body.as_bytes(),
        b"report body"
    );
    (kernel, session, done)
}

/// Assert against the actual HTTP request, rather than the persisted snapshot
/// alone: a new task must send history as data without replaying old tool calls.
fn assert_history(body: &Value, field: &str, kernel: &Kernel, source: &Task) {
    let messages = body[field].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().all(|message| message["role"] == "user"));
    assert_eq!(messages[1]["content"], "Follow up");
    let text = messages[0]["content"].as_str().unwrap();
    let (_, data) = text.split_once('\n').unwrap();
    let context: Value = serde_json::from_str(data).unwrap();
    assert_eq!(context["turns"].as_array().unwrap().len(), 1);
    let turn = &context["turns"][0];
    assert_eq!(turn["taskId"], source.id);
    assert_eq!(turn["messages"][0]["text"], "Create a report");
    assert_eq!(turn["messages"][1]["role"], "tool_call");
    assert_eq!(turn["messages"][2]["role"], "tool_result");
    assert_eq!(turn["messages"][3]["text"], "Done");
    assert_eq!(
        turn["artifacts"][0]["id"],
        kernel.list_artifacts(&source.id).unwrap()[0].id
    );
    for private in [
        "encrypted",
        "signature",
        "provider_replay",
        "pendingApproval",
    ] {
        assert!(!text.contains(private), "history leaked {private}");
    }
}

fn openai_done() -> Value {
    json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"Done"}]}]})
}

fn anthropic_done() -> Value {
    json!({"stop_reason":"end_turn","content":[{"type":"text","text":"Done"}]})
}

#[test]
fn openai_function_result_and_reasoning_are_replayed() {
    let output = json!([{"type":"reasoning","id":"r","encrypted_content":"encrypted"},{"type":"function_call","call_id":"c","name":"artifact_create","arguments":"{\"title\":\"Report\",\"content\":\"report body\"}"}]);
    let (base, handle) = fixture(vec![
        (200, json!({"status":"completed","output":output})),
        (
            200,
            json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"Done"}]}]}),
        ),
        (200, openai_done()),
    ]);
    let (mut kernel, session, source) = roundtrip(Box::new(
        OpenAiProvider::new(&base, "fixture-key", "fixture-model").unwrap(),
    ));
    assert_eq!(
        kernel.start_task(&session.id, "Follow up").unwrap().status,
        TaskStatus::Completed
    );
    let requests = handle.join().unwrap();
    assert!(requests[0].0.starts_with("POST /v1/responses "));
    assert_eq!(requests[0].1["parallel_tool_calls"], false);
    assert_wire_agent_prompt(
        &requests[0].1["instructions"],
        &fixture_agent_instructions(),
        1,
        7,
        0,
    );
    assert_wire_agent_prompt(
        &requests[1].1["instructions"],
        &fixture_agent_instructions(),
        2,
        6,
        1,
    );
    assert_eq!(requests[0].1["store"], false);
    assert_eq!(requests[1].1["input"][1], output[0]);
    assert_eq!(requests[1].1["input"][2], output[1]);
    assert_eq!(requests[1].1["input"][3]["type"], "function_call_output");
    assert_eq!(requests[1].1["input"][3]["call_id"], "c");
    assert!(
        requests[0]
            .0
            .to_lowercase()
            .contains("authorization: bearer fixture-key")
    );
    assert_history(&requests[2].1, "input", &kernel, &source);
}

#[test]
fn anthropic_tool_result_and_thinking_are_replayed() {
    let content = json!([{"type":"thinking","thinking":"reason","signature":"sig"},{"type":"tool_use","id":"c","name":"artifact_create","input":{"title":"Report","content":"report body"}}]);
    let (base, handle) = fixture(vec![
        (200, json!({"stop_reason":"tool_use","content":content})),
        (
            200,
            json!({"stop_reason":"end_turn","content":[{"type":"text","text":"Done"}]}),
        ),
        (200, anthropic_done()),
    ]);
    let (mut kernel, session, source) = roundtrip(Box::new(
        AnthropicProvider::new(&base, "fixture-key", "fixture-model").unwrap(),
    ));
    assert_eq!(
        kernel.start_task(&session.id, "Follow up").unwrap().status,
        TaskStatus::Completed
    );
    let requests = handle.join().unwrap();
    assert!(requests[0].0.starts_with("POST /v1/messages "));
    assert_wire_agent_prompt(
        &requests[0].1["system"],
        &fixture_agent_instructions(),
        1,
        7,
        0,
    );
    assert_wire_agent_prompt(
        &requests[1].1["system"],
        &fixture_agent_instructions(),
        2,
        6,
        1,
    );
    assert_eq!(requests[1].1["messages"][1]["content"], content);
    assert_eq!(
        requests[1].1["messages"][2]["content"][0]["tool_use_id"],
        "c"
    );
    assert!(
        requests[0]
            .0
            .to_lowercase()
            .contains("anthropic-version: 2023-06-01")
    );
    assert_history(&requests[2].1, "messages", &kernel, &source);
}

#[test]
fn gemini_function_result_and_signed_steps_are_replayed_without_remote_storage() {
    let output = json!([
        {"type":"thought","signature":"signed-thought"},
        {"type":"function_call","id":"c","name":"artifact_create","arguments":{"title":"Report","content":"report body"}}
    ]);
    let (base, handle) = fixture(vec![
        (200, json!({"status":"requires_action","steps":output})),
        (
            200,
            json!({"status":"completed","usage":{"total_input_tokens":90,"total_output_tokens":10},"steps":[{"type":"model_output","content":[{"type":"text","text":"Done"}]}]}),
        ),
    ]);
    let (kernel, _session, task) = roundtrip(Box::new(
        GeminiProvider::new(&base, "fixture-key", "fixture-model").unwrap(),
    ));
    let events = kernel.list_events(&task.id, 0, 100).unwrap();
    assert!(events.events.iter().any(|event| matches!(&event.data,
        fliuno_protocol::EventKind::ModelUsageReported {step: 2, usage} if usage.input_tokens == 90 && usage.output_tokens == 10
    )));
    let requests = handle.join().unwrap();
    assert!(requests[0].0.starts_with("POST /v1/interactions "));
    assert!(
        requests[0]
            .0
            .to_lowercase()
            .contains("x-goog-api-key: fixture-key")
    );
    assert_eq!(requests[0].1["store"], false);
    assert_eq!(requests[0].1["input"][0]["type"], "user_input");
    assert_wire_agent_prompt(
        &requests[0].1["system_instruction"],
        &fixture_agent_instructions(),
        1,
        7,
        0,
    );
    assert_wire_agent_prompt(
        &requests[1].1["system_instruction"],
        &fixture_agent_instructions(),
        2,
        6,
        1,
    );
    assert_eq!(requests[0].1["tools"][0]["type"], "function");
    assert_eq!(
        requests[0].1["tools"][0]["parameters"]["additionalProperties"],
        false
    );
    assert_eq!(requests[1].1["store"], false);
    assert_eq!(requests[1].1["input"][0]["type"], "user_input");
    assert_eq!(requests[1].1["input"][1], output[0]);
    assert_eq!(requests[1].1["input"][2], output[1]);
    assert_eq!(requests[1].1["input"][3]["type"], "function_result");
    assert_eq!(requests[1].1["input"][3]["name"], "artifact_create");
    assert_eq!(requests[1].1["input"][3]["call_id"], "c");
    assert_eq!(requests[1].1["input"][3]["result"][0]["type"], "text");
}

#[test]
fn gemini_streams_only_text_progress_and_sends_the_output_budget() {
    let events = [
        json!({"event_type":"step.start","index":0,"step":{"type":"model_output"}}),
        json!({"event_type":"step.delta","index":0,"delta":{"type":"text","text":"Do"}}),
        json!({"event_type":"step.delta","index":0,"delta":{"type":"text","text":"ne"}}),
        json!({"event_type":"step.stop","index":0}),
        json!({"event_type":"interaction.completed","interaction":{"status":"completed","usage":{"total_input_tokens":30,"total_output_tokens":4,"total_cached_tokens":20,"total_thought_tokens":7}}}),
    ];
    let peer = wire::Fixture::start(move |request| match request.path.as_str() {
        "/v1/models/fixture-model:countTokens" => {
            wire::Response::json(200, json!({"totalTokens":30}))
        }
        "/v1/interactions" => wire::Response::sse(sse_body(&events)),
        path => panic!("unexpected Gemini route {path}"),
    });
    let base = peer.url("/v1/");
    let provider = GeminiProvider::new(&base, "fixture-key", "fixture-model")
        .unwrap()
        .with_context_budget(
            ModelContextBudget::new(4096, 512)
                .unwrap()
                .with_provider_count(),
        )
        .unwrap();
    let (task, tools) = prepared_model_step();
    let preview = provider.draft_request_size(&task, &tools).unwrap().unwrap();
    assert!(peer.requests().is_empty());
    let mut progress = Vec::new();
    let turn = provider
        .next_with_progress_classified(&task, &tools, &CancellationToken::new(), &mut |event| {
            progress.push(event)
        })
        .unwrap();
    let requests = peer.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path, "/v1/models/fixture-model:countTokens");
    assert_eq!(requests[1].path, "/v1/interactions");
    assert_eq!(
        preview.generation_bytes,
        requests[1].headers["content-length"]
            .parse::<u64>()
            .unwrap()
    );
    assert_eq!(requests[1].body["stream"], true);
    assert_eq!(requests[1].body["store"], false);
    assert_eq!(
        requests[1].body["generation_config"]["max_output_tokens"],
        512
    );
    assert!(matches!(turn.decision, ModelDecision::Complete(text) if text == "Done"));
    let usage = turn.usage.unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (30, 4));
    assert_eq!(usage.cached_input_tokens, Some(20));
    assert_eq!(usage.reasoning_output_tokens, None);
    assert_eq!(
        progress,
        [
            ModelStreamEvent::TextDelta("Do".into()),
            ModelStreamEvent::TextDelta("ne".into())
        ]
    );
}

#[test]
fn gemini_completion_cannot_commit_an_unfinished_step() {
    let events = [
        json!({"event_type":"step.start","index":0,"step":{"type":"model_output"}}),
        json!({"event_type":"step.delta","index":0,"delta":{"type":"text","text":"Partial"}}),
        json!({"event_type":"interaction.completed","interaction":{"status":"completed"}}),
    ];
    let (base, handle) = sse_fixture(sse_body(&events));
    let provider = GeminiProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    let (task, tools) = prepared_model_step();
    let mut progress = Vec::new();
    let result = provider.next_with_progress_classified(
        &task,
        &tools,
        &CancellationToken::new(),
        &mut |event| progress.push(event),
    );
    handle.join().unwrap();
    assert!(matches!(result, Err(ModelError::OutcomeUnknown(_))));
    assert_eq!(
        progress,
        [
            ModelStreamEvent::TextDelta("Partial".into()),
            ModelStreamEvent::Reset
        ]
    );
}

#[test]
fn new_tasks_can_change_provider_without_replaying_signed_continuations() {
    for from_openai in [true, false] {
        let first_turn = if from_openai {
            json!({"status":"completed","output":[
                {"type":"reasoning","id":"r","encrypted_content":"encrypted"},
                {"type":"function_call","call_id":"c","name":"artifact_create","arguments":"{\"title\":\"Report\",\"content\":\"report body\"}"}
            ]})
        } else {
            json!({"stop_reason":"tool_use","content":[
                {"type":"thinking","thinking":"reason","signature":"sig"},
                {"type":"tool_use","id":"c","name":"artifact_create","input":{"title":"Report","content":"report body"}}
            ]})
        };
        let (base, source_wire) = fixture(vec![
            (200, first_turn),
            (
                200,
                if from_openai {
                    openai_done()
                } else {
                    anthropic_done()
                },
            ),
        ]);
        let source_provider: Box<dyn ModelProvider> = if from_openai {
            Box::new(OpenAiProvider::new(&base, "fixture-key", "model").unwrap())
        } else {
            Box::new(AnthropicProvider::new(&base, "fixture-key", "model").unwrap())
        };
        let (mut kernel, session, source) = roundtrip(source_provider);
        source_wire.join().unwrap();
        let (base, target_wire) = fixture(vec![(
            200,
            if from_openai {
                anthropic_done()
            } else {
                openai_done()
            },
        )]);
        let target: Box<dyn ModelProvider> = if from_openai {
            Box::new(AnthropicProvider::new(&base, "fixture-key", "model").unwrap())
        } else {
            Box::new(OpenAiProvider::new(&base, "fixture-key", "model").unwrap())
        };
        // The same task still requires its original provider's opaque blocks.
        assert!(
            target
                .next(&source, &[], &CancellationToken::new())
                .err()
                .unwrap()
                .contains("cannot switch providers")
        );
        kernel.set_model_provider(target);
        assert_eq!(
            kernel.start_task(&session.id, "Follow up").unwrap().status,
            TaskStatus::Completed
        );
        let wire = target_wire.join().unwrap();
        assert_history(
            &wire[0].1,
            if from_openai { "messages" } else { "input" },
            &kernel,
            &source,
        );
    }
}

#[test]
fn remote_error_bodies_never_enter_task_history() {
    let (base, handle) = fixture(vec![(
        401,
        json!({"error":"echoed-sensitive-fixture-value"}),
    )]);
    let mut kernel = Kernel::in_memory(Box::new(
        OpenAiProvider::new(&base, "fixture-key", "model").unwrap(),
    ))
    .unwrap();
    let ws = kernel
        .open_workspace(std::env::current_dir().unwrap().to_str().unwrap())
        .unwrap();
    let session = kernel.create_session(&ws.id).unwrap();
    let task = kernel.start_task(&session.id, "hello").unwrap();
    assert_eq!(task.status, TaskStatus::Interrupted);
    assert!(task.model_outcome_unknown);
    assert!(
        !serde_json::to_string(&task)
            .unwrap()
            .contains("echoed-sensitive")
    );
    assert!(task.output.unwrap().contains("401"));
    handle.join().unwrap();
}

#[test]
fn inline_media_is_dispatched_in_order_to_each_model_api() {
    use fliuno_protocol::{ImageMimeType, UserContentPart};
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+yhE0AAAAASUVORK5CYII=";
    const PDF: &str = "JVBERi0xLjQKMSAwIG9iago8PCAvVHlwZSAvQ2F0YWxvZyAvUGFnZXMgMiAwIFIgPj4KZW5kb2JqCjIgMCBvYmoKPDwgL1R5cGUgL1BhZ2VzIC9LaWRzIFszIDAgUl0gL0NvdW50IDEgPj4KZW5kb2JqCjMgMCBvYmoKPDwgL1R5cGUgL1BhZ2UgL1BhcmVudCAyIDAgUiAvTWVkaWFCb3ggWzAgMCAxMCAxMF0gPj4KZW5kb2JqCnhyZWYKMCA0CjAwMDAwMDAwMDAgNjU1MzUgZiAKMDAwMDAwMDAwOSAwMDAwMCBuIAowMDAwMDAwMDU4IDAwMDAwIG4gCjAwMDAwMDAxMTUgMDAwMDAgbiAKdHJhaWxlcgo8PCAvU2l6ZSA0IC9Sb290IDEgMCBSID4+CnN0YXJ0eHJlZgoxODQKJSVFT0YK";
    let (mut task, tools) = prepared_model_step();
    task.messages = vec![Message::UserParts {
        parts: vec![
            UserContentPart::Text {
                text: "Before".into(),
            },
            UserContentPart::Image {
                mime_type: ImageMimeType::Png,
                data: PNG.into(),
            },
            UserContentPart::Pdf { data: PDF.into() },
            UserContentPart::Text {
                text: "After".into(),
            },
        ],
    }];
    let cancellation = CancellationToken::new();
    let (base, wire) = fixture(vec![(
        200,
        json!({"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"Done"}]}]}),
    )]);
    let provider = OpenAiProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    provider.next(&task, &tools, &cancellation).unwrap();
    assert_eq!(
        wire.join().unwrap()[0].1["input"][0]["content"],
        json!([
            {"type":"input_text","text":"Before"},
            {"type":"input_image","image_url":format!("data:image/png;base64,{PNG}"),"detail":"auto"},
            {"type":"input_file","filename":"document.pdf","file_data":format!("data:application/pdf;base64,{PDF}")},
        {"type":"input_text","text":"After"},
        ])
    );

    let (base, wire) = fixture(vec![(
        200,
        json!({"stop_reason":"end_turn","content":[{"type":"text","text":"Done"}]}),
    )]);
    let provider = AnthropicProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    provider.next(&task, &tools, &cancellation).unwrap();
    assert_eq!(
        wire.join().unwrap()[0].1["messages"][0]["content"],
        json!([
            {"type":"text","text":"Before"},
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":PNG}},
            {"type":"document","source":{"type":"base64","media_type":"application/pdf","data":PDF}},
        {"type":"text","text":"After"},
        ])
    );

    let (base, wire) = fixture(vec![(
        200,
        json!({"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"Done"}]}]}),
    )]);
    let provider = GeminiProvider::new(&base, "fixture-key", "fixture-model").unwrap();
    provider.next(&task, &tools, &cancellation).unwrap();
    assert_eq!(
        wire.join().unwrap()[0].1["input"][0],
        json!({
            "type":"user_input","content":[
                {"type":"text","text":"Before"},
                {"type":"image","mime_type":"image/png","data":PNG},
                {"type":"document","mime_type":"application/pdf","data":PDF},
            {"type":"text","text":"After"},
            ]
        })
    );

    // Measure the same multibyte input with each adapter's real envelope. The
    // reserve is fixed in all three calls so only the input limit changes.
    if let Message::UserParts { parts } = &mut task.messages[0] {
        parts[0] = UserContentPart::Text {
            text: "\u{8bf7}\u{9605}\u{8bfb}".into(),
        };
    }
    let peer = wire::Fixture::start(|request| {
        let response = match request.path.as_str() {
            "/v1/responses" => openai_done(),
            "/v1/messages" => anthropic_done(),
            "/v1/interactions" => {
                json!({"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"Done"}]}]})
            }
            path => panic!("unexpected route: {path}"),
        };
        wire::Response::json(200, response)
    });
    let base = peer.url("/v1/");
    let key = "fixture-key";
    let model = "fixture-model";
    for name in ["openai", "anthropic", "gemini"] {
        let make = |allowance| -> Box<dyn ModelProvider> {
            let budget = ModelContextBudget::new(allowance + 512, 512).unwrap();
            match name {
                "openai" => Box::new(
                    OpenAiProvider::new(&base, key, model)
                        .unwrap()
                        .with_context_budget(budget),
                ),
                "anthropic" => Box::new(
                    AnthropicProvider::new(&base, key, model)
                        .unwrap()
                        .with_context_budget(budget),
                ),
                _ => Box::new(
                    GeminiProvider::new(&base, key, model)
                        .unwrap()
                        .with_context_budget(budget)
                        .unwrap(),
                ),
            }
        };
        let before = peer.requests().len();
        // Measure and enforce the limit within the same prompt profile.
        // A larger budget would select the full prompt and change the body.
        make(8 * 1024)
            .next_classified(&task, &tools, &cancellation)
            .unwrap();
        let wire = peer.requests();
        let exact: u32 = wire[before].headers["content-length"].parse().unwrap();
        assert!(
            exact < 8 * 1024,
            "fixture must stay under the measurement budget"
        );
        make(exact)
            .next_classified(&task, &tools, &cancellation)
            .unwrap();
        let result = make(exact - 1).next_classified(&task, &tools, &cancellation);
        assert!(
            matches!(result, Err(ModelError::InputBudgetExceeded(error)) if error.report.as_ref().is_some_and(|report|
                report.kind == fliuno_protocol::ModelBudgetLimit::LocalJsonBytes
                    && report.limit == u64::from(exact - 1)
                    && report.observed == u64::from(exact)
                    && report.observed_is_lower_bound
            )),
            "unexpected rejection for {name}"
        );
        let wire = peer.requests();
        assert_eq!(wire.len(), before + 2);
        assert_eq!(wire[before].body, wire[before + 1].body);
    }
}

#[test]
fn configured_reasoning_is_encoded_by_each_native_adapter_and_bound_to_runs() {
    use fliuno_config::{ModelSettings, Provider, ReasoningEffort};

    let key =
        std::env::temp_dir().join(format!("fliuno-effort-fixture-{}.key", std::process::id()));
    std::fs::write(&key, "fixture-key\n").unwrap();
    let (task, tools) = prepared_model_step();
    for (provider, path, setting, effort) in [
        (
            Provider::OpenAi,
            "responses",
            "/reasoning/effort",
            ReasoningEffort::Max,
        ),
        (
            Provider::Anthropic,
            "messages",
            "/output_config/effort",
            ReasoningEffort::Max,
        ),
        (
            Provider::Gemini,
            "interactions",
            "/generation_config/thinking_level",
            ReasoningEffort::XHigh,
        ),
    ] {
        // The wire input is the assertion here. An error response works for all
        // three adapters without fabricating a model's capability metadata.
        let (base, requests) = fixture(vec![(400, json!({})), (400, json!({}))]);
        let mut settings = ModelSettings {
            provider,
            base_url: Some(base),
            name: Some("fixture-model".into()),
            api_key_file: Some(key.clone()),
            reasoning_effort: Some(effort),
            ..Default::default()
        };
        let (_, configured) = fliuno_providers::from_settings(&settings).unwrap();
        settings.reasoning_effort = None;
        let (_, default) = fliuno_providers::from_settings(&settings).unwrap();
        assert_eq!(configured.model_identity(), default.model_identity());
        assert_ne!(
            configured.persistent_identity(),
            default.persistent_identity()
        );
        assert_eq!(configured.reasoning_effort(), Some(effort.as_str()));
        for adapter in [configured, default] {
            assert!(
                adapter
                    .next_classified(&task, &tools, &CancellationToken::new())
                    .is_err()
            );
        }
        let records = requests.join().unwrap();
        assert!(records[0].0.starts_with(&format!("POST /v1/{path} ")));
        assert_eq!(records[0].1.pointer(setting), Some(&json!(effort.as_str())));
        assert!(records[1].1.pointer(setting).is_none());
    }
    std::fs::remove_file(key).unwrap();
    let invalid = ModelSettings {
        provider: Provider::Gemini,
        reasoning_effort: Some(ReasoningEffort::Max),
        ..Default::default()
    };
    assert!(
        fliuno_providers::from_settings(&invalid)
            .err()
            .unwrap()
            .contains("does not accept reasoning_effort")
    );
}

#[test]
fn discovers_models_using_native_authentication_and_cursors_without_generation() {
    use fliuno_config::{ModelSettings, Provider};
    use fliuno_providers::discover_models;

    let key =
        std::env::temp_dir().join(format!("fliuno-catalog-fixture-{}.key", std::process::id()));
    std::fs::write(&key, "fixture-key\n").unwrap();
    let cases = [
        (
            Provider::OpenAi,
            "GET /v1/models ",
            "authorization: bearer fixture-key",
            None,
            json!({"data":[{"id":"fixture"},{"id":"fixture"}]}),
            json!({"id":"fixture"}),
            None,
        ),
        (
            Provider::Anthropic,
            "GET /v1/models?limit=100&after_id=older ",
            "x-api-key: fixture-key",
            Some("older"),
            json!({
                "data": [
                    {"id": "retired", "lifecycle": "retired"},
                    {
                        "id": "fixture",
                        "display_name": "Fixture",
                        "max_input_tokens": 200000,
                        "max_tokens": 64000,
                        "capabilities": {
                            "thinking": {"supported": true},
                            "effort": {
                                "supported": true,
                                "low": {"supported": true},
                                "high": {"supported": false},
                                "xhigh": null,
                                "max": {"supported": true}
                            }
                        }
                    }
                ],
                "has_more": true,
                "last_id": "more"
            }),
            json!({
                "id": "fixture",
                "displayName": "Fixture",
                "maxInputTokens": 200000,
                "maxOutputTokens": 64000,
                "supportsThinking": true,
                "reasoningEfforts": ["low", "max"]
            }),
            Some("more"),
        ),
        (
            Provider::Gemini,
            "GET /v1/models?pageSize=100&pageToken=older%2B%2B ",
            "x-goog-api-key: fixture-key",
            Some("older++"),
            json!({
                "models": [
                    {"name": "models/embed", "supportedGenerationMethods": ["embedContent"]},
                    {
                        "name": "models/fixture",
                        "supportedGenerationMethods": ["generateContent"],
                        "inputTokenLimit": 1048576,
                        "outputTokenLimit": 0,
                        "thinking": false
                    }
                ],
                "nextPageToken": "more"
            }),
            json!({"id": "fixture", "maxInputTokens": 1048576, "supportsThinking": false}),
            Some("more"),
        ),
    ];
    for (provider, route, auth, cursor, response, model, next) in cases {
        let (base, handle) = fixture(vec![(200, response)]);
        let settings = ModelSettings {
            provider,
            base_url: Some(base),
            api_key_file: Some(key.clone()),
            ..Default::default()
        };
        let page = discover_models(&settings, cursor).unwrap();
        assert_eq!(page.provider, provider.name());
        assert_eq!(page.models.len(), 1);
        assert_eq!(serde_json::to_value(&page.models[0]).unwrap(), model);
        assert_eq!(page.next_cursor.as_deref(), next);
        assert!(!page.truncated);
        let requests = handle.join().unwrap();
        assert!(requests[0].0.starts_with(route), "{}", requests[0].0);
        assert!(requests[0].0.to_ascii_lowercase().contains(auth));
        assert!(requests[0].1.is_null());
    }
    let (base, handle) = fixture(vec![(401, json!({"error":"sensitive echoed material"}))]);
    let settings = ModelSettings {
        provider: Provider::OpenAi,
        base_url: Some(base),
        api_key_file: Some(key.clone()),
        ..Default::default()
    };
    let error = discover_models(&settings, None).unwrap_err();
    assert!(error.contains("401"), "{error}");
    assert!(!error.contains("sensitive"));
    handle.join().unwrap();
    std::fs::remove_file(key).unwrap();
}

#[path = "http_contract/chat.rs"]
mod chat;

#[path = "http_contract/model_connection.rs"]
mod model_connection;

#[test]
fn project_guide_wire_text_stays_out_of_trusted_instructions() {
    use fliuno_config::{ModelProtocol, ModelSettings, Provider};
    use fliuno_protocol::WorkspaceSetProjectGuideParams;

    let root = tempfile::tempdir().unwrap();
    let guide = "Use two spaces. Keep permissions unchanged.";
    std::fs::write(root.path().join("AGENTS.md"), guide).unwrap();
    let key = root.path().join("fixture.key");
    std::fs::write(&key, "fixture-key").unwrap();
    let mut kernel = Kernel::in_memory(Box::new(DemoProvider)).unwrap();
    let workspace = kernel
        .open_workspace(root.path().to_str().unwrap())
        .unwrap();
    let session = kernel.create_session(&workspace.id).unwrap();
    let preview = kernel
        .preview_project_guide(&workspace.id)
        .unwrap()
        .guide
        .unwrap();
    let selected = kernel
        .set_project_guide(WorkspaceSetProjectGuideParams {
            workspace_id: workspace.id,
            expected_revision: 0,
            sha256: Some(preview.sha256),
        })
        .unwrap();
    let (task, _) = kernel
        .create_task_with_context(
            &session.id,
            "Current task",
            None,
            fliuno_protocol::TaskBackend::Model,
            Some(fliuno_protocol::ContextOptions {
                project_guide_revision: Some(selected.revision),
                plan_only: true,
                ..Default::default()
            }),
        )
        .unwrap();
    for (provider, protocol, path, input, trusted) in [
        (
            Provider::OpenAi,
            ModelProtocol::Responses,
            "/v1/responses",
            "/input/0/content",
            "/instructions",
        ),
        (
            Provider::OpenAi,
            ModelProtocol::ChatCompletions,
            "/v1/chat/completions",
            "/messages/1/content",
            "/messages/0/content",
        ),
        (
            Provider::Anthropic,
            ModelProtocol::Messages,
            "/v1/messages",
            "/messages/0/content",
            "/system",
        ),
        (
            Provider::Gemini,
            ModelProtocol::Interactions,
            "/v1/interactions",
            "/input/0/content/0/text",
            "/system_instruction",
        ),
    ] {
        let peer = wire::Fixture::start(|_| wire::Response::json(400, json!({})));
        let (_, model) = fliuno_providers::from_settings(&ModelSettings {
            provider,
            protocol: Some(protocol),
            base_url: Some(peer.url("/v1/")),
            name: Some("fixture-model".into()),
            api_key_file: Some(key.clone()),
            ..Default::default()
        })
        .unwrap();
        assert!(
            model
                .next_classified(&task, &[], &CancellationToken::new())
                .is_err()
        );
        let calls = peer.requests();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].path, path);
        let body = &calls[0].body;
        let text = body.pointer(input).unwrap().as_str().unwrap();
        assert!(text.contains(guide) && text.contains("configured permissions take precedence"));
        assert!(!text.contains("Planning mode is active"));
        let instructions = body.pointer(trusted).unwrap().as_str().unwrap();
        assert_wire_agent_prompt(
            body.pointer(trusted).unwrap(),
            &fliuno_core::agent_instructions_for(&task, &[], false),
            1,
            7,
            0,
        );
        assert!(instructions.contains("## Planning mode is active"));
        assert!(!instructions.contains(guide));
        assert!(!instructions.contains("workspace_edit_text"));
        assert!(!instructions.contains("artifact_create"));
    }
}
