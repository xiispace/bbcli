//! Wire format of the one MCP tool bbcli uses: `call_api` at `/mcp`.
//!
//! Since 3.22 Bytebase refuses browser-login (OAuth) tokens on the v1 API —
//! "MCP tokens are only accepted at /mcp" — so `client` tunnels those calls
//! through `call_api`, which takes the same method and protojson body and
//! answers with the API's own status and body. This module only builds and
//! parses messages; sending, token refresh and session state stay in `client`.

use anyhow::{anyhow, bail, Context, Result};
use reqwest::StatusCode;
use serde_json::{json, Value};

pub const PATH: &str = "/mcp";

/// The revision asked for. The server is stateful and refuses the sessionless
/// revisions (2026-07-28 on), so this must stay below them.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// An open session. The server pins it to the account that opened it, not to
/// one access token, so it survives a token refresh.
#[derive(Clone)]
pub struct Session {
    pub id: Option<String>,
    pub protocol_version: String,
}

/// What `call_api` relayed: the v1 API's own status and body.
#[derive(Debug, PartialEq)]
pub struct ApiReply {
    pub status: StatusCode,
    pub body: Value,
}

/// The outcome of a `call_api` call that reached the tool.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Api(ApiReply),
    /// The server's API has no such method.
    UnknownOperation(String),
}

pub fn initialize() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            // None declared, so the server never sends a form to fill in
            // mid-call: nobody is there to answer one.
            "capabilities": {},
            "clientInfo": {"name": "bbcli", "version": env!("CARGO_PKG_VERSION")},
        },
    })
}

pub fn initialized() -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
}

pub fn call_api(service: &str, method: &str, args: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "call_api",
            "arguments": {"operationId": format!("{service}/{method}"), "body": args},
        },
    })
}

pub fn parse_session(id: Option<String>, body: &str) -> Result<Session> {
    let result = parse_result(body).context("MCP handshake failed")?;
    Ok(Session {
        id,
        protocol_version: result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or(PROTOCOL_VERSION)
            .to_string(),
    })
}

pub fn parse_api_reply(body: &str) -> Result<Reply> {
    let result = parse_result(body)?;
    // The tool itself refused (unknown operation, binary response): there is
    // no API status to relay, only its text.
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let text = result
            .pointer("/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or("(no message)");
        // The tool has no code for this, only the sentence.
        if text.starts_with("unknown operation") {
            return Ok(Reply::UnknownOperation(text.to_string()));
        }
        bail!("the server's call_api tool refused the call: {text}");
    }
    let output = result
        .get("structuredContent")
        .context("call_api returned no structured content")?;
    let status = output
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|s| StatusCode::from_u16(s as u16).ok())
        .context("call_api returned no HTTP status")?;
    Ok(Reply::Api(ApiReply {
        status,
        body: output.get("response").cloned().unwrap_or(Value::Null),
    }))
}

/// The `result` of the JSON-RPC response in `body`, which is either one JSON
/// object or an SSE stream that may carry notifications ahead of it.
fn parse_result(body: &str) -> Result<Value> {
    let message = match serde_json::from_str::<Value>(body) {
        Ok(v) => Some(v),
        Err(_) => sse_messages(body).find(|m| m.get("id").is_some() && m.get("method").is_none()),
    };
    // The request was accepted, so its effect is unknown — the same trap as a
    // client timeout.
    let mut message = message.ok_or_else(|| {
        anyhow!(
            "the MCP response ended without a result — the server may still have \
             executed the call; check its status before retrying"
        )
    })?;
    if let Some(err) = message.get("error") {
        let text = err.get("message").and_then(Value::as_str);
        bail!("MCP error: {}", text.unwrap_or("(no message)"));
    }
    message
        .get_mut("result")
        .map(Value::take)
        .context("MCP response carried neither a result nor an error")
}

/// The JSON messages of an SSE body. One event's payload may span several
/// `data:` lines; a blank line ends it.
fn sse_messages(body: &str) -> impl Iterator<Item = Value> {
    let mut events = vec![String::new()];
    for line in body.lines() {
        if line.is_empty() {
            events.push(String::new());
        } else if let Some(data) = line.strip_prefix("data:") {
            let event = events.last_mut().expect("starts non-empty");
            event.push_str(data);
            event.push('\n');
        }
    }
    events
        .into_iter()
        .filter_map(|e| serde_json::from_str(&e).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api_reply(body: &str) -> ApiReply {
        match parse_api_reply(body).unwrap() {
            Reply::Api(reply) => reply,
            other => panic!("expected an API reply, got {other:?}"),
        }
    }

    #[test]
    fn a_reply_is_found_behind_keepalives_and_notifications() {
        let body = concat!(
            "event: message\ndata: \n\n",
            "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/message\"}\n\n",
            "data: {\"jsonrpc\":\"2.0\",\"id\":1,\n",
            "data: \"result\":{\"structuredContent\":{\"status\":200,\"response\":{\"a\":1}}}}\n\n",
        );
        let reply = api_reply(body);
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body, json!({"a": 1}));
    }

    #[test]
    fn a_refused_api_call_keeps_the_connect_body_that_decides_the_next_step() {
        let refused = json!({"code": "permission_denied", "message": "no", "details": [1]});
        let body = json!({"id": 1, "result": {"structuredContent":
            {"status": 403, "response": refused, "error": "no"}}});
        let reply = api_reply(&body.to_string());
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        assert_eq!(reply.body, refused);
    }

    #[test]
    fn a_cut_off_stream_warns_that_the_call_may_have_run() {
        for body in ["", "event: message\ndata: {\"id\":1,\"resu"] {
            let err = parse_api_reply(body).unwrap_err().to_string();
            assert!(err.contains("before retrying"), "{body:?}: {err}");
        }
    }

    #[test]
    fn a_tool_or_protocol_error_is_never_a_result() {
        let tool = json!({"id": 1, "result": {"isError": true,
            "content": [{"type": "text", "text": "binary response not supported"}]}});
        let err = parse_api_reply(&tool.to_string()).unwrap_err().to_string();
        assert!(err.contains("binary response not supported"), "{err}");
        let rpc = json!({"id": 1, "error": {"code": -32600, "message": "bad session"}});
        let err = parse_api_reply(&rpc.to_string()).unwrap_err().to_string();
        assert!(err.contains("bad session"), "{err}");
    }

    /// Kept apart from other refusals: the database lookup falls back on it.
    #[test]
    fn an_unknown_operation_is_its_own_outcome() {
        let body = json!({"id": 1, "result": {"isError": true,
            "content": [{"type": "text", "text": "unknown operation X/Y, use search_api"}]}});
        assert_eq!(
            parse_api_reply(&body.to_string()).unwrap(),
            Reply::UnknownOperation("unknown operation X/Y, use search_api".to_string())
        );
    }
}
