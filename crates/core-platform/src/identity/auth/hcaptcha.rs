//! `App\Rules\Hcaptcha` over `App\Support\Security\HcaptchaVerifier`.
//!
//! When `hcaptcha.enabled` is off the rule does not exist, so a body without a captcha passes;
//! when it is on the field is `required|string` and then checked against
//! `https://api.hcaptcha.com/siteverify` with `secret`, `response` and, when the request has
//! one, `remoteip`. A non-2xx answer or a body without `"success": true` fails the rule.
//!
//! The HTTP call is behind [`HcaptchaClient`] so the differential harness can answer it without
//! the internet, and so a test can prove the exact form body PHP sends.

use serde_json::Value;

/// `config/hcaptcha.php`'s three knobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HcaptchaSettings {
    pub enabled: bool,
    pub secret: String,
    pub verify_url: String,
}

impl Default for HcaptchaSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            secret: String::new(),
            verify_url: "https://api.hcaptcha.com/siteverify".to_owned(),
        }
    }
}

/// The form post the verifier makes.
#[async_trait::async_trait]
pub trait HcaptchaClient: Send + Sync {
    /// `Http::asForm()->timeout(5)->post($url, $payload)`; `Ok((status, body))`.
    async fn post_form(&self, url: &str, fields: &[(&str, String)]) -> Result<(u16, Value), String>;
}

/// The verifier.
pub struct HcaptchaVerifier<'a, C: HcaptchaClient> {
    pub settings: &'a HcaptchaSettings,
    pub client: &'a C,
}

impl<'a, C: HcaptchaClient> HcaptchaVerifier<'a, C> {
    /// `isEnabled()`.
    pub fn is_enabled(&self) -> bool {
        self.settings.enabled
    }

    /// `verify($response, $remoteIp)`: `true` when the captcha is off, even for an empty body.
    ///
    /// # Errors
    ///
    /// The transport's own failure, which the caller treats as a failed verification: PHP
    /// catches `ConnectionException` and answers the rule's sentence.
    pub async fn verify(&self, response: &str, remote_ip: Option<&str>) -> Result<bool, String> {
        if !self.settings.enabled {
            return Ok(true);
        }

        if response.is_empty() {
            return Ok(false);
        }

        if self.settings.secret.is_empty() {
            return Ok(false);
        }

        let mut fields = vec![
            ("secret".to_owned(), self.settings.secret.clone()),
            ("response".to_owned(), response.to_owned()),
        ];
        if let Some(ip) = remote_ip.filter(|ip| !ip.is_empty()) {
            fields.push(("remoteip".to_owned(), ip.to_owned()));
        }

        let borrowed: Vec<(&str, String)> = fields
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect();

        match self.client.post_form(&self.settings.verify_url, &borrowed).await {
            Ok((status, body)) if (200..300).contains(&status) => {
                Ok(body.get("success").and_then(Value::as_bool).unwrap_or(false))
            }
            _ => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    type PostedForm = (String, Vec<(String, String)>);

    #[derive(Default)]
    struct FakeClient {
        calls: Mutex<Vec<PostedForm>>,
        answer: Mutex<(u16, Value)>,
    }

    #[async_trait::async_trait]
    impl HcaptchaClient for FakeClient {
        async fn post_form(&self, url: &str, fields: &[(&str, String)]) -> Result<(u16, Value), String> {
            self.calls.lock().expect("calls").push((
                url.to_owned(),
                fields
                    .iter()
                    .map(|(key, value)| ((*key).to_owned(), value.clone()))
                    .collect(),
            ));

            Ok(self.answer.lock().expect("answer").clone())
        }
    }

    #[tokio::test]
    async fn a_disabled_captcha_accepts_an_empty_response_without_calling_out() {
        let client = FakeClient::default();
        let settings = HcaptchaSettings::default();
        let verifier = HcaptchaVerifier {
            settings: &settings,
            client: &client,
        };

        assert!(verifier.verify("", None).await.expect("offline"));
        assert!(client.calls.lock().expect("calls").is_empty());
    }

    #[tokio::test]
    async fn an_enabled_captcha_posts_the_form_and_reads_success() {
        let client = FakeClient::default();
        *client.answer.lock().expect("answer") = (200, serde_json::json!({ "success": true }));
        let settings = HcaptchaSettings {
            enabled: true,
            secret: "s3cret".to_owned(),
            verify_url: "https://api.hcaptcha.com/siteverify".to_owned(),
        };
        let verifier = HcaptchaVerifier {
            settings: &settings,
            client: &client,
        };

        assert!(verifier.verify("token", Some("203.0.113.7")).await.expect("online"));

        let calls = client.calls.lock().expect("calls");
        assert_eq!(calls[0].0, settings.verify_url);
        assert_eq!(calls[0].1[0], ("secret".to_owned(), "s3cret".to_owned()));
        assert_eq!(calls[0].1[2], ("remoteip".to_owned(), "203.0.113.7".to_owned()));
    }

    #[tokio::test]
    async fn an_unsuccessful_body_is_a_failed_captcha() {
        let client = FakeClient::default();
        *client.answer.lock().expect("answer") = (200, serde_json::json!({ "success": false }));
        let settings = HcaptchaSettings {
            enabled: true,
            secret: "s3cret".to_owned(),
            ..Default::default()
        };
        let verifier = HcaptchaVerifier {
            settings: &settings,
            client: &client,
        };

        assert!(!verifier.verify("token", None).await.expect("online"));
    }
}
