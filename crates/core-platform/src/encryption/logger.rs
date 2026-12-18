use super::audit::{DecryptSourceContext, DecryptionContext};

/// `InvoicePayloadDecryptLogger`: the trace that answers "why was this gateway payload
/// decrypted?" — the invoice, the operation, whether the cache served it, and the explicit
/// source labels a caller pushed.
///
/// PHP writes to a dedicated `invoice_payload_decrypt` channel. The port writes one `info`
/// line on the crate's target instead of owning a log channel, so a host decides where it
/// lands; the fields are PHP's, including `sources`.
#[derive(Default)]
pub struct InvoicePayloadDecryptLogger {
    /// `config('encryption.log_invoice_payload_decrypts')`; off by default, as in PHP.
    enabled: bool,
}

impl InvoicePayloadDecryptLogger {
    pub fn enabled(enabled: bool) -> Self {
        Self { enabled }
    }

    /// `shouldLog()`: on, and an invoice payload column.
    pub fn should_log(&self, context: &DecryptionContext) -> bool {
        self.enabled
            && context.resource_type == "invoices"
            && matches!(
                context.field.as_str(),
                "gateway_request_payload" | "gateway_response_payload"
            )
    }

    pub fn log(&self, context: &DecryptionContext, cache_hit: bool, operation: &str) {
        if !self.should_log(context) {
            return;
        }

        let sources = DecryptSourceContext::labels();

        tracing::info!(
            target: "invoice_payload_decrypt",
            invoice_id = context.resource_id.as_deref().unwrap_or(""),
            field = context.field.as_str(),
            operation = operation,
            cache_hit = cache_hit,
            purpose = context.purpose.as_deref().unwrap_or(""),
            sources = ?sources,
            "invoice_payload_decrypt"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_invoice_payload_columns_log() {
        let logger = InvoicePayloadDecryptLogger::enabled(true);

        assert!(logger.should_log(&DecryptionContext::new(
            "invoices",
            Some("1".to_owned()),
            "gateway_request_payload"
        )));
        assert!(logger.should_log(&DecryptionContext::new(
            "invoices",
            Some("1".to_owned()),
            "gateway_response_payload"
        )));
        assert!(!logger.should_log(&DecryptionContext::new("invoices", Some("1".to_owned()), "notes")));
        assert!(!logger.should_log(&DecryptionContext::new(
            "users",
            Some("1".to_owned()),
            "gateway_request_payload"
        )));
        assert!(
            !InvoicePayloadDecryptLogger::default().should_log(&DecryptionContext::new(
                "invoices",
                Some("1".to_owned()),
                "gateway_request_payload"
            ))
        );
    }
}
