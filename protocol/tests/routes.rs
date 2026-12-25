use fastllm_protocol::{to_chat, Projection};
use serde_json::json;

#[test]
fn roundtrip_tools_and_turns() {
    let input = json!({"max_tokens":128,"system":[{"type":"text","text":"system"}],"tools":[{"name":"Read","input_schema":{"type":"object"}}],"messages":[
        {"role":"user","content":"hello"},
        {"role":"assistant","content":[{"type":"thinking","thinking":"check"},{"type":"tool_use","id":"abc","name":"Read","input":{"file_path":"a"}}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"abc","content":[{"type":"text","text":"done"}]}]}
    ]});
    let req = to_chat("messages", &input).unwrap();
    assert_eq!(req["messages"][0]["role"], "system");
    assert_eq!(
        req["messages"][2]["tool_calls"][0]["function"]["arguments"],
        r#"{"file_path":"a"}"#
    );
    assert_eq!(
        req["messages"][3],
        json!({"role":"tool","content":"done","tool_call_id":"abc"})
    );
    assert_eq!(req["tools"][0]["function"]["parameters"]["type"], "object");
    let r=to_chat("responses",&json!({"input":[{"type":"function_call","call_id":"abc","name":"Read","arguments":"{}"},{"type":"function_call_output","call_id":"abc","output":"result"}]})).unwrap();
    assert_eq!(r["messages"][1]["tool_call_id"], "abc");
}

#[test]
fn text_tools_and_tail_usage() {
    for api in ["messages", "responses"] {
        let mut p = Projection::new(api, "model", "test", 0);
        let mut events = vec![];
        for delta in [
            json!({"reasoning_content":"plan"}),
            json!({"content":"ok"}),
            json!({"tool_calls":[{"id":"abc","index":0,"function":{"name":"Read","arguments":"{\"x\":"}}]}),
            json!({"tool_calls":[{"id":"xyz","index":1,"function":{"name":"Search","arguments":"{}"}},{"index":0,"function":{"arguments":"1}"}}]}),
        ] {
            events.extend(p.push(&json!({"choices":[{"delta":delta}]})).unwrap())
        }
        events.extend(
            p.push(&json!({"choices":[{"finish_reason":"tool_calls"}]}))
                .unwrap(),
        );
        events.extend(p.push(&json!({"choices":[],"usage":{"prompt_tokens":11,"prompt_tokens_details":{"cached_tokens":3},"completion_tokens":6}})).unwrap());
        let (value, end) = p.finish().unwrap();
        events.extend(end);
        if api == "messages" {
            assert_eq!(value["content"][2]["input"], json!({"x":1}));
            assert_eq!(value["content"][3]["id"], "xyz");
            assert_eq!(value["usage"]["input_tokens"], 8);
            assert_eq!(value["usage"]["cache_read_input_tokens"], 3);
            assert_eq!(events.last().unwrap()["type"], "message_stop");
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e["type"] == "content_block_stop")
                    .count(),
                4
            )
        } else {
            assert_eq!(value["output"][3]["call_id"], "xyz");
            assert_eq!(value["usage"]["total_tokens"], 17);
            assert_eq!(events.last().unwrap()["type"], "response.completed");
            for (i, e) in events.iter().enumerate() {
                assert_eq!(e["sequence_number"], i)
            }
        }
    }
}

#[test]
fn truncated_or_invalid_calls_never_execute() {
    for reason in ["length", "tool_calls", ""] {
        let mut p = Projection::new("messages", "model", "id", 1);
        let delta = json!({"tool_calls":[{"id":"x","function":{"name":"Write","arguments":"{"}}]});
        p.push(&json!({"choices":[{"delta":delta,"finish_reason":reason}]}))
            .unwrap();
        if reason == "length" {
            let (v, _) = p.finish().unwrap();
            assert_eq!(v["stop_reason"], "max_tokens");
            assert_eq!(v["content"], json!([]))
        } else {
            assert!(p.finish().is_err())
        }
    }
}

#[test]
fn rejects_lossy_conversions() {
    for (api, body) in [
        (
            "responses",
            json!({"input":"a","previous_response_id":"prev"}),
        ),
        (
            "responses",
            json!({"input":"a","tools":[{"type":"web_search"}]}),
        ),
        (
            "messages",
            json!({"max_tokens":32,"messages":[{"role":"user","content":[{"type":"image"}]}]}),
        ),
        ("completions", json!({"prompt":["a","b"]})),
        ("completions", json!({"prompt":"a","echo":true})),
    ] {
        assert!(to_chat(api, &body).is_err())
    }
}
