//! The auth endpoints' rules: `App\Domain\Identity\Http\Requests\Auth\*`, each one built by
//! hand so a 422 matches PHP's field order, sentence and attribute label.
//!
//! Three things make these worth porting rather than delegating to a validator:
//!
//! * `hcaptcha`: only gated in when `hcaptcha.enabled` is on, and then verified against
//!   hCaptcha itself — a rule that fails with its own sentence, not `validation.required`.
//! * `digits:6`: a length rule that counts digits, not characters.
//! * `Password::defaults()`: one field that can answer three messages at once (mixed case,
//!   number, symbol), after the length rule has already passed.

use serde_json::{Map, Value};

use super::super::requests::{
    Errors, FieldErrors, is_blank, message, required_string, sent, sent_value, text_of, valid_email,
};
use crate::settings::Incoming;

/// The failed hCaptcha check: `validation.hcaptcha`, joined to a field that then stops.
///
/// # Errors
///
/// [`FieldErrors`] with `h-captcha-response`, which is the 422 PHP's custom rule produces.
pub fn hcaptcha_failure(field: &str, locale: &str) -> FieldErrors {
    let mut errors = Errors::default();
    errors.add(
        field,
        message(
            locale,
            "hcaptcha",
            &[(":attribute", super::super::requests::attribute(locale, field))],
        ),
    );

    errors.finish()
}

/// `LoginRequest::rules()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub email: String,
    pub password: String,
    pub remember_me: bool,
    pub hcaptcha_response: Option<String>,
}

impl Login {
    /// `loginRules()`, with the captcha rules merged in when the setting is on.
    pub fn validate(input: &Incoming, hcaptcha_enabled: bool, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        email_field(input, locale, &mut errors);
        required_string(input, "password", 0, locale, &mut errors);
        boolean_field(input, "remember_me", locale, &mut errors);
        if hcaptcha_enabled {
            hcaptcha_field(input, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            email: text_of(input, "email").unwrap_or_default(),
            password: text_of(input, "password").unwrap_or_default(),
            remember_me: truthy_value(input.get("remember_me")),
            hcaptcha_response: sent_value(input, "h-captcha-response"),
        })
    }
}

/// `RegisterRequest::rules()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub name: String,
    pub email: String,
    pub password: String,
    pub hcaptcha_response: Option<String>,
}

impl Register {
    /// `registerRules()`: the e-mail must be unused, and the password meets the global minimum.
    pub fn validate(
        input: &Incoming,
        email_taken: bool,
        hcaptcha_enabled: bool,
        locale: &str,
    ) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        required_string(input, "name", 255, locale, &mut errors);
        email_field(input, locale, &mut errors);
        if email_taken {
            errors.add(
                "email",
                message(locale, "unique", &[(":attribute", attribute_of("email", locale))]),
            );
        }

        // `'password' => ['required', 'string', 'confirmed', Password::defaults()]`: every
        // rule runs on an absent field too, which is why PHP's 422 carries `*:password#1`.
        // `confirmed` is implicit-only, so it stays silent until a password is sent.
        password_field(input, "password", locale, &mut errors);
        if sent(input, "password") {
            confirmation(input, true, locale, &mut errors);
        }
        if hcaptcha_enabled {
            hcaptcha_field(input, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            name: text_of(input, "name").unwrap_or_default(),
            email: text_of(input, "email").unwrap_or_default(),
            password: text_of(input, "password").unwrap_or_default(),
            hcaptcha_response: sent_value(input, "h-captcha-response"),
        })
    }
}

/// `ResetPasswordRequest::rules()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetPassword {
    pub token: String,
    pub email: String,
    pub password: String,
    pub hcaptcha_response: Option<String>,
}

impl ResetPassword {
    pub fn validate(input: &Incoming, hcaptcha_enabled: bool, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        required_string(input, "token", 0, locale, &mut errors);
        email_field(input, locale, &mut errors);
        if sent(input, "password") {
            password_field(input, "password", locale, &mut errors);
            confirmation(input, true, locale, &mut errors);
        }
        if hcaptcha_enabled {
            hcaptcha_field(input, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            token: text_of(input, "token").unwrap_or_default(),
            email: text_of(input, "email").unwrap_or_default(),
            password: text_of(input, "password").unwrap_or_default(),
            hcaptcha_response: sent_value(input, "h-captcha-response"),
        })
    }
}

/// `ForgotPasswordRequest::rules()`: an e-mail that exists is not required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgotPassword {
    pub email: String,
    pub hcaptcha_response: Option<String>,
}

impl ForgotPassword {
    pub fn validate(input: &Incoming, hcaptcha_enabled: bool, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        email_field(input, locale, &mut errors);
        if hcaptcha_enabled {
            hcaptcha_field(input, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            email: text_of(input, "email").unwrap_or_default(),
            hcaptcha_response: sent_value(input, "h-captcha-response"),
        })
    }
}

/// `ChangePasswordRequest::rules()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangePassword {
    pub current_password: String,
    pub password: String,
}

impl ChangePassword {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        required_string(input, "current_password", 0, locale, &mut errors);
        if sent(input, "password") {
            password_field(input, "password", locale, &mut errors);
            confirmation(input, true, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            current_password: text_of(input, "current_password").unwrap_or_default(),
            password: text_of(input, "password").unwrap_or_default(),
        })
    }
}

/// `TwoFactorCodeRequest::rules()`: `digits:6`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorCode {
    pub code: String,
}

impl TwoFactorCode {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();
        digits_field(input, "code", 6, locale, &mut errors);

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            code: text_of(input, "code").unwrap_or_default(),
        })
    }
}

/// `TwoFactorLoginRequest::rules()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwoFactorLogin {
    pub two_factor_token: String,
    pub code: String,
    pub hcaptcha_response: Option<String>,
}

impl TwoFactorLogin {
    pub fn validate(input: &Incoming, hcaptcha_enabled: bool, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        required_string(input, "two_factor_token", 0, locale, &mut errors);
        digits_field(input, "code", 6, locale, &mut errors);
        if hcaptcha_enabled {
            hcaptcha_field(input, locale, &mut errors);
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            two_factor_token: text_of(input, "two_factor_token").unwrap_or_default(),
            code: text_of(input, "code").unwrap_or_default(),
            hcaptcha_response: sent_value(input, "h-captcha-response"),
        })
    }
}

/// `UpdateLocaleRequest::rules()`: `in:<accepted>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateLocale {
    pub locale: String,
}

impl UpdateLocale {
    pub fn validate(input: &Incoming, accepted: &[String], locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        match required_string(input, "locale", 0, locale, &mut errors) {
            Some(chosen) if !accepted.iter().any(|allowed| allowed == &chosen) => {
                errors.add(
                    "locale",
                    message(locale, "in", &[(":attribute", attribute_of("locale", locale))]),
                );
            }
            _ => {}
        }

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            locale: text_of(input, "locale").unwrap_or_default(),
        })
    }
}

/// `DiscordAuthorizeUrlRequest::rules()`: `intent` is `profile`, the path is at most 512.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordAuthorizeUrl {
    pub intent: String,
    pub return_path: String,
}

impl DiscordAuthorizeUrl {
    pub fn validate(input: &Incoming, locale: &str) -> Result<Self, FieldErrors> {
        let mut errors = Errors::default();

        if let Some(intent) = required_string(input, "intent", 0, locale, &mut errors)
            && intent != "profile"
        {
            errors.add(
                "intent",
                message(locale, "in", &[(":attribute", attribute_of("intent", locale))]),
            );
        }
        required_string(input, "return_path", 512, locale, &mut errors);

        let errors = errors.finish();
        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            intent: text_of(input, "intent").unwrap_or_default(),
            return_path: text_of(input, "return_path").unwrap_or_default(),
        })
    }
}

/// `required|string|email`, no length bound of its own (`max:255` where PHP names one).
pub(super) fn email_field(input: &Incoming, locale: &str, errors: &mut Errors) {
    let Some(value) = input.get("email") else {
        errors.add(
            "email",
            message(locale, "required", &[(":attribute", attribute_of("email", locale))]),
        );
        return;
    };

    if is_blank(&value) {
        errors.add(
            "email",
            message(locale, "required", &[(":attribute", attribute_of("email", locale))]),
        );
        return;
    }

    let Some(text) = value.as_str() else {
        errors.add(
            "email",
            message(locale, "string", &[(":attribute", attribute_of("email", locale))]),
        );
        return;
    };

    if !valid_email(text) {
        errors.add(
            "email",
            message(locale, "email", &[(":attribute", attribute_of("email", locale))]),
        );
    }
}

/// `Password::defaults()` after the required/string check the caller already ran.
fn password_field(input: &Incoming, field: &str, locale: &str, errors: &mut Errors) {
    match input.get(field) {
        Some(value) if is_blank(&value) => {
            errors.add(
                field,
                message(locale, "required", &[(":attribute", attribute_of(field, locale))]),
            );
        }
        Some(Value::String(_)) => errors.password(input, field, locale),
        Some(_) => {
            errors.add(
                field,
                message(locale, "string", &[(":attribute", attribute_of(field, locale))]),
            );
        }
        None => {
            errors.add(
                field,
                message(locale, "required", &[(":attribute", attribute_of(field, locale))]),
            );
        }
    }
}

/// `confirmed`: `required` (create) or `required_with:password`, then `same:password`.
fn confirmation(input: &Incoming, required: bool, locale: &str, errors: &mut Errors) {
    let label = attribute_of("password_confirmation", locale);
    let other = attribute_of("password", locale);

    let sent_and_filled = input
        .get("password_confirmation")
        .is_some_and(|value| !is_blank(&value));

    if sent_and_filled {
        let matches = input.get("password_confirmation").as_ref().and_then(Value::as_str)
            == input.get("password").as_ref().and_then(Value::as_str);
        if !matches {
            errors.add(
                "password_confirmation",
                message(locale, "same", &[(":attribute", label), (":other", other)]),
            );
        }

        return;
    }

    if required || sent(input, "password") {
        let rule = if required { "required" } else { "required_with" };
        errors.add(
            "password_confirmation",
            message(locale, rule, &[(":attribute", label), (":values", other)]),
        );
    }
}

/// `boolean`: accepted spellings are `1`/`0`, `"1"`/`"0"`, `true`/`false`.
fn boolean_field(input: &Incoming, field: &str, locale: &str, errors: &mut Errors) {
    let Some(value) = input.get(field) else {
        return;
    };

    let ok = match &value {
        Value::Bool(_) => true,
        Value::Number(number) => matches!(number.as_i64(), Some(0 | 1)),
        Value::String(text) => matches!(text.as_str(), "0" | "1" | "true" | "false"),
        Value::Null => false,
        _ => false,
    };

    if !ok {
        errors.add(
            field,
            message(locale, "boolean", &[(":attribute", attribute_of(field, locale))]),
        );
    }
}

/// `digits:6`: exactly six decimal digits, as a string or a number.
fn digits_field(input: &Incoming, field: &str, digits: usize, locale: &str, errors: &mut Errors) {
    let Some(value) = input.get(field) else {
        errors.add(
            field,
            message(locale, "required", &[(":attribute", attribute_of(field, locale))]),
        );
        return;
    };

    let text = match &value {
        Value::String(text) if !text.trim().is_empty() => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => {
            errors.add(
                field,
                message(locale, "required", &[(":attribute", attribute_of(field, locale))]),
            );
            return;
        }
    };

    let well_formed = text.len() == digits && text.chars().all(|character| character.is_ascii_digit());
    if !well_formed {
        errors.add(
            field,
            message(
                locale,
                "digits",
                &[
                    (":attribute", attribute_of(field, locale)),
                    (":digits", digits.to_string()),
                ],
            ),
        );
    }
}

/// The captcha rule as `ValidatesHcaptcha` merges it in: `required|string` here, the upstream
/// call made by the handler once the body parsed.
fn hcaptcha_field(input: &Incoming, locale: &str, errors: &mut Errors) {
    required_string(input, "h-captcha-response", 0, locale, errors);
}

fn attribute_of(field: &str, locale: &str) -> String {
    super::super::requests::attribute(locale, field)
}

/// `$request->boolean($field)`: PHP's `filter_var` reading of a scalar, `false` when absent.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => matches!(number.as_i64(), Some(1)),
        Some(Value::String(text)) => matches!(text.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"),
        _ => false,
    }
}

/// The same reading for an owned value, which `Incoming::get` hands back.
pub(super) fn truthy_value(value: Option<Value>) -> bool {
    truthy(value.as_ref())
}

/// `$request->validated()` as a JSON object, for the service calls that read only part of it.
#[allow(dead_code)]
pub(super) fn object(input: &Incoming) -> Map<String, Value> {
    match input {
        Incoming::Json(Value::Object(object)) => object.clone(),
        Incoming::Form(pairs) => pairs
            .iter()
            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
            .collect(),
        _ => Map::new(),
    }
}
