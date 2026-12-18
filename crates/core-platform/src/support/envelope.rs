//! `App\Support\ApiResponder`: `{status, message, data?}` for every API answer.
//!
//! Success carries `data` only when there is data; an error carries it only when the
//! failure attaches a payload (a validation object, a conflict detail). The key order is
//! the contract — a client reads `status` first, and a byte comparison against PHP sees
//! `{"status":"success","message":…,"data":…}` in that order.
//!
//! `code` is the status the caller asked for; PHP hands it straight to
//! `response()->json($body, $code)`, so `ApiResponder::error('…')` with no code answers
//! `200` with an `error` body. That is the PHP behaviour, and copying it here is the
//! point: a caller that forgets a status shows the same defect on both sides.

use laravel::Error;
use laravel::http::{IntoResponse, Json, Response, StatusCode};
use serde_json::{Map, Value};

/// `ApiResponder::success()`: `200` unless the caller picks another code.
pub fn success(data: Option<Value>, message: Option<String>, code: u16) -> Response {
    respond("success", message, code, data)
}

/// `ApiResponder::success($data, $message, 201)` at its usual call sites.
pub fn created(data: Option<Value>, message: Option<String>) -> Response {
    respond("success", message, 201, data)
}

/// `ApiResponder::error()`: `400` at its usual call sites, and `200` when the caller
/// leaves the code at its default, exactly as PHP does.
pub fn error(message: String, code: u16, data: Option<Value>) -> Response {
    respond("error", Some(message), code, data)
}

/// The same envelope as a [`laravel::Error`], for a handler that returns `?`.
///
/// The error carries the envelope's status, and [`ApiExceptionEnvelope`] renders the body
/// from it — one renderer, so a failure answered through `?` and one built by hand cannot
/// drift.
pub fn error_of(message: String, code: u16, _data: Option<Value>) -> Error {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);

    Error::new(status, EnvelopeMessage(message))
}

/// A sentence the envelope renderer prints verbatim, without resolving a language key.
#[derive(Debug)]
pub struct EnvelopeMessage(pub String);

impl std::fmt::Display for EnvelopeMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EnvelopeMessage {}

/// The bare body, for a caller that wraps it in its own status.
pub fn body(status: &str, message: Option<String>, data: Option<Value>) -> Value {
    let mut object = Map::new();
    object.insert("status".to_owned(), Value::String(status.to_owned()));
    object.insert("message".to_owned(), message.map_or(Value::Null, Value::String));
    if let Some(data) = data {
        object.insert("data".to_owned(), data);
    }

    Value::Object(object)
}

fn respond(kind: &str, message: Option<String>, code: u16, data: Option<Value>) -> Response {
    // An unrecognisable number leaves the transport at 200, which is what PHP does when the
    // framework refuses the status it was handed.
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);

    IntoResponse::into_response((status, Json(body(kind, message, data))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The transport shape of a response: its status and its serialized body.
    fn rendered(response: Response) -> (u16, String) {
        let status = response.status().as_u16();
        let body = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(async move {
                use ::http_body_util::BodyExt as _;

                response.into_http().into_body().collect().await
            });

        (
            status,
            String::from_utf8(body.expect("body").to_bytes().to_vec()).expect("utf-8"),
        )
    }

    #[test]
    fn success_omits_missing_data() {
        let (status, body) = rendered(success(None, None, 200));

        assert_eq!(status, 200);
        assert_eq!(body, r#"{"status":"success","message":null}"#);
    }

    #[test]
    fn success_keeps_key_order() {
        let (_, body) = rendered(success(
            Some(serde_json::json!([1, 2])),
            Some("Listed.".to_owned()),
            200,
        ));

        assert_eq!(body, r#"{"status":"success","message":"Listed.","data":[1,2]}"#);
    }

    #[test]
    fn an_error_without_a_code_answers_200_as_php_does() {
        let (status, _) = rendered(error("Nope.".to_owned(), 200, None));

        assert_eq!(status, 200);
    }

    #[test]
    fn an_error_keeps_its_payload() {
        let (status, body) = rendered(error(
            "Nope.".to_owned(),
            422,
            Some(serde_json::json!({ "field": ["bad"] })),
        ));

        assert_eq!(status, 422);
        assert_eq!(body, r#"{"status":"error","message":"Nope.","data":{"field":["bad"]}}"#);
    }
}
