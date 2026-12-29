//! Stateless text, inline image and function-call projections over OpenAI Chat Completions.
//! No HTTP, engine, device or agent dependency.
use serde_json::{json, Value};
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, String>;

pub const ROUTES: [&str; 4] = ["chat/completions", "completions", "responses", "messages"];
pub const IMAGE_ROUTE: &str = "images/generations";
pub fn known(api: &str) -> bool {
    ROUTES.contains(&api) || api == IMAGE_ROUTE
}
pub fn translates(api: &str) -> bool {
    matches!(api, "messages" | "responses" | "completions")
}

fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing {key}"))
}
fn text(v: &Value) -> Result<String> {
    if let Some(s) = v.as_str() {
        return Ok(s.to_string());
    }
    let mut s = String::new();
    for block in v.as_array().ok_or("Expected text or text blocks")? {
        match block["type"].as_str() {
            Some("input_text" | "output_text" | "text") => {
                s.push_str(block["text"].as_str().ok_or("Missing text")?)
            }
            _ => return Err("Only text content is supported".into()),
        }
    }
    Ok(s)
}
// Protocol conversion never reads a local file or contacts a URL.
fn inline_image(b: &Value) -> Result<String> {
    let url = match b["type"].as_str() {
        Some("image") if b["source"]["type"] == "base64" => {
            let s = &b["source"];
            let mime = string(s, "media_type")?;
            if !matches!(mime, "image/png" | "image/jpeg") {
                return Err("Unsupported image type".into());
            }
            format!("data:{mime};base64,{}", string(s, "data")?)
        }
        Some("input_image") => string(b, "image_url")?.to_string(),
        Some("image_url") => string(&b["image_url"], "url")?.to_string(),
        _ => return Err("Unsupported image input".into()),
    };
    let data = url
        .strip_prefix("data:image/png;base64,")
        .or_else(|| url.strip_prefix("data:image/jpeg;base64,"))
        .ok_or("Expected inline PNG or JPEG")?;
    let bytes = data.trim_end_matches('=');
    if data.len() > 12 * 1024 * 1024
        || bytes.is_empty()
        || data.len() - bytes.len() > 2
        || data.len() % 4 != 0
        || !bytes
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || x == b'+' || x == b'/')
    {
        return Err("Invalid base64 image".into());
    }
    Ok(url)
}
fn has_image(content: &Value) -> bool {
    content.as_array().is_some_and(|a| {
        a.iter().any(|v| {
            matches!(
                v["type"].as_str(),
                Some("image" | "image_url" | "input_image")
            )
        })
    })
}
pub fn images(api: &str, v: &Value) -> Result<bool> {
    let rows = match api {
        "messages" | "chat/completions" => &v["messages"],
        "responses" => &v["input"],
        _ => return Ok(false),
    };
    let mut seen = false;
    for row in rows.as_array().into_iter().flatten() {
        if !has_image(&row["content"]) {
            continue;
        }
        if row["role"] != "user" {
            return Err("Images require user role".into());
        }
        for b in row["content"].as_array().into_iter().flatten() {
            if matches!(
                b["type"].as_str(),
                Some("image" | "image_url" | "input_image")
            ) {
                inline_image(b)?;
                seen = true;
            }
        }
    }
    Ok(seen)
}
fn visual(role: &str, blocks: &Value) -> Result<Value> {
    if role != "user" {
        return Err("Only user image input is supported".into());
    }
    let mut out = vec![];
    for b in blocks.as_array().ok_or("Expected content parts")? {
        out.push(match b["type"].as_str() {
            Some("text" | "input_text") => {
                json!({"type":"text","text":b["text"].as_str().ok_or("Expected text")?})
            }
            Some("image" | "input_image") => {
                json!({"type":"image_url","image_url":{"url":inline_image(b)?}})
            }
            _ => return Err("Unsupported mixed image content".into()),
        });
    }
    Ok(json!({"role":role,"content":out}))
}
fn tool(id: &str, name: &str, args: &str) -> Value {
    json!({"id":id,"type":"function","function":{"name":name,"arguments":args}})
}
fn msg(role: &str, content: String) -> Value {
    json!({"role":role,"content":content})
}
fn messages(v: &Value, out: &mut Vec<Value>) -> Result<()> {
    if !v["system"].is_null() {
        out.push(msg("system", text(&v["system"])?))
    }
    let input = v["messages"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("Missing messages")?;
    for turn in input {
        let role = string(turn, "role")?;
        if !matches!(role, "user" | "assistant") {
            return Err("Invalid role".into());
        }
        if has_image(&turn["content"]) {
            out.push(visual(role, &turn["content"])?);
            continue;
        }
        let mut calls = vec![];
        let mut thought = String::new();
        let mut body = String::new();
        if let Some(blocks) = turn["content"].as_array() {
            for b in blocks {
                match b["type"].as_str() {
                    Some("text") => body.push_str(b["text"].as_str().ok_or("Missing text")?),
                    Some("thinking") if role == "assistant" => {
                        thought.push_str(b["thinking"].as_str().unwrap_or(""))
                    }
                    Some("tool_use") if role == "assistant" && b["input"].is_object() => calls
                        .push(tool(
                            string(b, "id")?,
                            string(b, "name")?,
                            &b["input"].to_string(),
                        )),
                    Some("tool_result") if role == "user" => {
                        let mut s = text(&b["content"])?;
                        if b["is_error"] == true {
                            s.insert_str(0, "Error: ")
                        }
                        out.push(json!({"role":"tool","tool_call_id":string(b,"tool_use_id")?,"content":s}));
                    }
                    _ => return Err("Unsupported Messages block or role".into()),
                }
            }
        } else {
            body = text(&turn["content"])?
        }
        if !body.is_empty() || !calls.is_empty() || !thought.is_empty() {
            let mut m = msg(role, body);
            if !calls.is_empty() {
                m["tool_calls"] = json!(calls)
            }
            if !thought.is_empty() {
                m["reasoning_content"] = json!(thought)
            }
            out.push(m);
        }
    }
    Ok(())
}
fn responses(v: &Value, out: &mut Vec<Value>) -> Result<()> {
    if !v["previous_response_id"].is_null()
        || v["store"] == true
        || v["background"] == true
        || !v["conversation"].is_null()
        || (!v["text"]["format"].is_null() && v["text"]["format"]["type"] != "text")
    {
        return Err("Only stateless Responses with text output are supported".into());
    }
    if !v["instructions"].is_null() {
        out.push(msg("system", text(&v["instructions"])?))
    }
    if let Some(s) = v["input"].as_str() {
        out.push(msg("user", s.into()));
        return Ok(());
    }
    for item in v["input"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or("Missing input")?
    {
        match item["type"].as_str(){
            Some("function_call")=>{
                let call=tool(string(item,"call_id")?,string(item,"name")?,string(item,"arguments")?);
                if let Some(m)=out.last_mut().filter(|m|m["tool_calls"].is_array()){
                    m["tool_calls"].as_array_mut().unwrap().push(call);
                }else{
                    out.push(json!({"role":"assistant","content":"","tool_calls":[call]}))
                }
            }
            Some("function_call_output")=>out.push(json!({"role":"tool","tool_call_id":string(item,"call_id")?,"content":text(&item["output"])?})),
            Some("reasoning") if item["encrypted_content"].is_null()=>{},
            Some("message")|None=>{
                let role=match string(item,"role")?{
                    "developer"|"system"=>"system",r@("assistant"|"user")=>r,_=>return Err("Unsupported role".into())
                };
                if has_image(&item["content"]){out.push(visual(role,&item["content"])?)}else{out.push(msg(role,text(&item["content"])?))}
            }
            _=>return Err("Unsupported Responses item".into())
        }
    }
    Ok(())
}

pub fn to_chat(api: &str, v: &Value) -> Result<Value> {
    let mut out = vec![];
    let mut body = json!({});
    for k in [
        "model",
        "stream",
        "temperature",
        "top_p",
        "top_k",
        "max_tokens",
        "seed",
        "stop",
        "presence_penalty",
        "frequency_penalty",
        "repetition_penalty",
        "parallel_tool_calls",
    ] {
        if !v[k].is_null() {
            body[k] = v[k].clone()
        }
    }
    if !v["stream"].is_null() && !v["stream"].is_boolean() {
        return Err("Invalid stream".into());
    }
    if v["n"].as_u64().unwrap_or(1) != 1
        || !v["logprobs"].is_null()
        || v["best_of"].as_u64().unwrap_or(1) != 1
    {
        return Err("Only one choice without logprobs is supported".into());
    }
    match api {
        "messages" => {
            if v["max_tokens"].as_u64().unwrap_or(0) == 0 {
                return Err("Positive max_tokens required".into());
            }
            messages(v, &mut out)?;
            if !v["stop_sequences"].is_null() {
                body["stop"] = v["stop_sequences"].clone()
            }
            if v["thinking"]["type"] == "disabled" {
                body["enable_thinking"] = json!(false)
            }
            if let Some(s) = v["output_config"]["effort"].as_str() {
                body["reasoning_effort"] = json!(s)
            }
        }
        "responses" => {
            responses(v, &mut out)?;
            if !v["max_output_tokens"].is_null() {
                body["max_tokens"] = v["max_output_tokens"].clone()
            }
            if let Some(s) = v["reasoning"]["effort"].as_str() {
                body["reasoning_effort"] = json!(s)
            }
        }
        "completions" => {
            if v["echo"] == true || !v["suffix"].is_null() || !v["tools"].is_null() {
                return Err("Only a single plain text prompt is supported".into());
            }
            out.push(msg("user", string(v, "prompt")?.to_owned()))
        }
        _ => return Err("Unknown protocol".into()),
    }
    if out.is_empty() {
        return Err("Empty input".into());
    }
    body["messages"] = Value::Array(out);
    if !v["tools"].is_null() {
        let mut tools = vec![];
        for t in v["tools"].as_array().ok_or("Invalid tools")? {
            if (api == "responses" && t["type"] != "function")
                || (api == "messages" && !t["type"].is_null() && t["type"] != "custom")
            {
                return Err("Unsupported tool type".into());
            }
            let schema = &t[if api == "messages" {
                "input_schema"
            } else {
                "parameters"
            }];
            let mut f = json!({"name":string(t,"name")?});
            if !schema.is_null() {
                f["parameters"] = schema.clone()
            }
            if let Some(d) = t["description"].as_str() {
                f["description"] = json!(d)
            }
            if let Some(strict) = t["strict"].as_bool() {
                f["strict"] = json!(strict)
            }
            tools.push(json!({"type":"function","function":f}))
        }
        body["tools"] = Value::Array(tools);
    }
    let choice = &v["tool_choice"];
    if !choice.is_null() {
        body["tool_choice"] = match choice.as_str().or_else(|| choice["type"].as_str()) {
            Some("auto" | "none" | "required") => choice
                .as_str()
                .map_or_else(|| choice["type"].clone(), |s| json!(s)),
            Some("any") => json!("required"),
            Some("tool" | "function") => {
                json!({"type":"function","function":{"name":string(choice,"name")?}})
            }
            _ => return Err("Unsupported tool_choice".into()),
        };
        if choice["disable_parallel_tool_use"] == true {
            body["parallel_tool_calls"] = json!(false)
        }
    }
    if body["stream"] == true {
        body["stream_options"] = json!({"include_usage":true})
    }
    Ok(body)
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

/// One state machine for JSON and SSE. Text flows immediately. Parallel tool
/// arguments are joined by index before emitting a complete function call.
pub struct Projection {
    api: String,
    model: String,
    id: String,
    ts: u64,
    seq: usize,
    usage: Value,
    reason: String,
    opened: bool,
    thinking: bool,
    part: String,
    output: Vec<Value>,
    calls: BTreeMap<u64, Call>,
}
impl Projection {
    pub fn new(api: &str, model: &str, id: &str, ts: u64) -> Self {
        let prefix = match api {
            "messages" => "msg",
            "responses" => "resp",
            _ => "cmpl",
        };
        Self {
            api: api.into(),
            model: model.into(),
            id: format!("{prefix}_{id}"),
            ts,
            seq: 0,
            usage: Value::Null,
            reason: String::new(),
            opened: false,
            thinking: false,
            part: String::new(),
            output: vec![],
            calls: BTreeMap::new(),
        }
    }
    fn event(&mut self, kind: &str, mut v: Value) -> Value {
        v["type"] = json!(kind);
        if self.api == "responses" {
            v["sequence_number"] = json!(self.seq)
        }
        self.seq += 1;
        v
    }
    fn usage(&self) -> Value {
        let input = self.usage["prompt_tokens"].as_u64().unwrap_or_default();
        let cached = self.usage["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .unwrap_or_default()
            .min(input);
        let output = self.usage["completion_tokens"].as_u64().unwrap_or_default();
        match self.api.as_str() {
            "messages" => {
                json!({"input_tokens":input-cached,"cache_read_input_tokens":cached,"output_tokens":output})
            }
            "responses" => {
                json!({"input_tokens":input,"input_tokens_details":{"cached_tokens":cached},"output_tokens":output,"total_tokens":input.saturating_add(output)})
            }
            _ => self.usage.clone(),
        }
    }
    fn result(&self, end: bool) -> Value {
        let limit = self.reason == "length";
        match self.api.as_str() {
            "messages" => {
                json!({"id":self.id,"type":"message","role":"assistant","content":self.output,"model":self.model,
                "stop_reason":if !end{None}else if limit{Some("max_tokens")}else if self.reason=="tool_calls"||self.output.iter().any(|x|x["type"]=="tool_use"){Some("tool_use")}else{Some("end_turn")},
                "stop_sequence":null,"usage":self.usage()})
            }
            "responses" => {
                json!({"id":self.id,"object":"response","created_at":self.ts,"model":self.model,
                "output":self.output,"status":if !end{"in_progress"}else if limit{"incomplete"}else{"completed"},
                "error":null,"incomplete_details":if limit{json!({"reason":"max_output_tokens"})}else{Value::Null},"usage":self.usage()})
            }
            _ => self.completion(&self.part, Some(&self.reason)),
        }
    }
    fn completion(&self, s: &str, finish: Option<&str>) -> Value {
        let mut v = json!({"id":self.id,"created":self.ts,"object":"text_completion","model":self.model,
            "choices":[{"text":s,"index":0,"logprobs":null,"finish_reason":finish}]});
        if finish.is_some() {
            v["usage"] = self.usage()
        }
        v
    }
    fn item_id(&self) -> String {
        format!("item_{}_{}", self.id, self.output.len())
    }
    fn part(&self) -> Value {
        if self.thinking {
            json!({"type":"summary_text","text":self.part})
        } else {
            json!({"type":"output_text","text":self.part,"annotations":[]})
        }
    }
    fn item(&self, done: bool) -> Value {
        let parts = if done { vec![self.part()] } else { vec![] };
        if self.thinking {
            json!({"id":self.item_id(),"type":"reasoning","summary":parts})
        } else {
            json!({"id":self.item_id(),"type":"message","role":"assistant","status":if done{"completed"}else{"in_progress"},"content":parts})
        }
    }
    fn meta(&self) -> Value {
        let mut v = json!({"output_index":self.output.len(),"item_id":self.item_id()});
        v[if self.thinking {
            "summary_index"
        } else {
            "content_index"
        }] = json!(0);
        v
    }
    fn close(&mut self, out: &mut Vec<Value>) {
        if !self.opened {
            return;
        }
        let i = self.output.len();
        let item = if self.api == "messages" {
            out.push(self.event("content_block_stop", json!({"index":i})));
            if self.thinking {
                json!({"type":"thinking","thinking":self.part})
            } else {
                json!({"type":"text","text":self.part})
            }
        } else {
            let item = self.item(true);
            let mut v = self.meta();
            v["text"] = json!(self.part);
            out.push(self.event(
                if self.thinking {
                    "response.reasoning_summary_text.done"
                } else {
                    "response.output_text.done"
                },
                v,
            ));
            let mut v = self.meta();
            v["part"] = self.part();
            out.push(self.event(
                if self.thinking {
                    "response.reasoning_summary_part.done"
                } else {
                    "response.content_part.done"
                },
                v,
            ));
            out.push(self.event(
                "response.output_item.done",
                json!({"output_index":i,"item":item}),
            ));
            item
        };
        self.output.push(item);
        self.part.clear();
        self.opened = false;
    }
    fn piece(&mut self, s: &str, thinking: bool, out: &mut Vec<Value>) {
        if s.is_empty() {
            return;
        }
        if self.api == "completions" {
            if !thinking {
                self.part.push_str(s);
                out.push(self.completion(s, None))
            }
            return;
        }
        if self.opened && self.thinking != thinking {
            self.close(out)
        }
        let i = self.output.len();
        if !self.opened {
            self.opened = true;
            self.thinking = thinking;
            if self.api == "messages" {
                let b = if thinking {
                    json!({"type":"thinking","thinking":""})
                } else {
                    json!({"type":"text","text":""})
                };
                out.push(self.event("content_block_start", json!({"index":i,"content_block":b})))
            } else {
                out.push(self.event(
                    "response.output_item.added",
                    json!({"output_index":i,"item":self.item(false)}),
                ));
                let mut v = self.meta();
                v["part"] = self.part();
                out.push(self.event(
                    if thinking {
                        "response.reasoning_summary_part.added"
                    } else {
                        "response.content_part.added"
                    },
                    v,
                ));
            }
        }
        self.part.push_str(s);
        if self.api == "messages" {
            let d = if thinking {
                json!({"type":"thinking_delta","thinking":s})
            } else {
                json!({"type":"text_delta","text":s})
            };
            out.push(self.event("content_block_delta", json!({"index":i,"delta":d})));
        } else {
            let mut v = self.meta();
            v["delta"] = json!(s);
            out.push(self.event(
                if thinking {
                    "response.reasoning_summary_text.delta"
                } else {
                    "response.output_text.delta"
                },
                v,
            ));
        }
    }
    pub fn push(&mut self, chunk: &Value) -> Result<Vec<Value>> {
        let mut events = vec![];
        if !chunk["error"].is_null() {
            return Err("Engine returned a stream error".into());
        }
        if chunk["usage"].is_object() {
            self.usage = chunk["usage"].clone()
        }
        if self.seq == 0 {
            if self.api == "messages" {
                events.push(self.event("message_start", json!({"message":self.result(false)})))
            }
            if self.api == "responses" {
                for kind in ["response.created", "response.in_progress"] {
                    events.push(self.event(kind, json!({"response":self.result(false)})))
                }
            }
        }
        let choice = &chunk["choices"][0];
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.reason = reason.into()
        }
        let m = if choice["delta"].is_object() {
            &choice["delta"]
        } else {
            &choice["message"]
        };
        for (key, thought) in [("reasoning_content", true), ("content", false)] {
            if let Some(s) = m[key].as_str() {
                self.piece(s, thought, &mut events)
            }
        }
        if let Some(calls) = m["tool_calls"].as_array() {
            for (idx, c) in calls.iter().enumerate() {
                let idx = c["index"].as_u64().unwrap_or(idx as u64);
                if idx >= 128 {
                    return Err("Too many function calls".into());
                }
                let entry = self.calls.entry(idx).or_default();
                if let Some(id) = c["id"].as_str() {
                    if !id.is_empty() {
                        entry.id = id.into()
                    }
                }
                if let Some(name) = c["function"]["name"].as_str() {
                    entry.name.push_str(name)
                }
                if let Some(args) = c["function"]["arguments"].as_str() {
                    entry.args.push_str(args)
                }
            }
        }
        Ok(events)
    }
    pub fn finish(mut self) -> Result<(Value, Vec<Value>)> {
        if self.reason.is_empty() {
            return Err("Missing finish_reason".into());
        }
        let mut out = vec![];
        self.close(&mut out);
        if self.reason != "length" {
            for (idx, c) in std::mem::take(&mut self.calls) {
                if c.name.is_empty() {
                    return Err("Incomplete tool call".into());
                }
                let i = self.output.len();
                let id = if c.id.is_empty() {
                    format!("call_{}_{idx}", self.id)
                } else {
                    c.id
                };
                let args = if c.args.is_empty() {
                    "{}".into()
                } else {
                    c.args
                };
                let parsed: Value =
                    serde_json::from_str(&args).map_err(|_| "Invalid function arguments")?;
                if !parsed.is_object() {
                    return Err("Expected function arguments object".into());
                }
                if self.api == "messages" {
                    let mut block = json!({"type":"tool_use","id":id,"name":c.name,"input":{}});
                    out.push(self.event(
                        "content_block_start",
                        json!({"index":i,"content_block":block}),
                    ));
                    out.push(self.event(
                        "content_block_delta",
                        json!({"index":i,"delta":{"type":"input_json_delta","partial_json":args}}),
                    ));
                    out.push(self.event("content_block_stop", json!({"index":i})));
                    block["input"] = parsed;
                    self.output.push(block);
                } else if self.api == "responses" {
                    let mut item = json!({"id":self.item_id(),"call_id":id,"type":"function_call","status":"in_progress","name":c.name,"arguments":""});
                    out.push(self.event(
                        "response.output_item.added",
                        json!({"output_index":i,"item":item}),
                    ));
                    out.push(self.event(
                        "response.function_call_arguments.delta",
                        json!({"output_index":i,"item_id":self.item_id(),"delta":args}),
                    ));
                    out.push(self.event("response.function_call_arguments.done",json!({"output_index":i,"item_id":self.item_id(),"arguments":args,"name":c.name})));
                    item["status"] = json!("completed");
                    item["arguments"] = json!(args);
                    out.push(self.event(
                        "response.output_item.done",
                        json!({"output_index":i,"item":item}),
                    ));
                    self.output.push(item);
                }
            }
        }
        let result = self.result(true);
        match self.api.as_str() {
            "messages" => {
                out.push(self.event("message_delta",json!({"delta":{"stop_reason":result["stop_reason"],"stop_sequence":null},"usage":result["usage"]})));
                out.push(self.event("message_stop", json!({})));
            }
            "responses" => out.push(self.event(
                if self.reason == "length" {
                    "response.incomplete"
                } else {
                    "response.completed"
                },
                json!({"response":result}),
            )),
            _ => out.push(self.completion("", Some(&self.reason))),
        }
        Ok((result, out))
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    #[test]
    fn project_images_without_external_references() {
        let src = json!({"messages":[{"role":"user","content":[{"type":"text","text":"one"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AQID"}},{"type":"text","text":"two"}]}],"max_tokens":8});
        let v = to_chat("messages", &src).unwrap();
        assert_eq!(
            v["messages"][0]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AQID"
        );
        assert_eq!(v["messages"][0]["content"][2]["text"], "two");
        let mut r = json!({"input":[{"role":"user","content":[{"type":"input_image","image_url":"data:image/jpeg;base64,AA=="}]}]});
        assert!(images("responses", &r).unwrap());
        assert!(to_chat("responses", &r).is_ok());
        for url in [
            "https://example.test/image.png",
            "file:///tmp/pic",
            "data:text/plain;base64,AA==",
            "data:image/png;base64,AA!+",
            "data:image/png;base64,",
        ] {
            r["input"][0]["content"][0]["image_url"] = json!(url);
            assert!(images("responses", &r).is_err());
            assert!(to_chat("responses", &r).is_err());
        }
    }
}
