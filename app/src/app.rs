use laravel::foundation::ApplicationBuilder;
use laravel::{Application, model};

use crate::http::errors::ApiErrorsProvider;
use crate::http::middleware::normalize_cors::normalize_cors;
use crate::http::middleware::require_spa_request_header::require_spa_request_header;
use crate::http::middleware::set_locale::set_locale;
use crate::models::User;
use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_services(|app| {
            app.singleton(async |app| {
                let encryption = app.config().section::<crate::config::Encryption>();
                let rules = core_platform::encryption::EncryptionRules {
                    kms_key_id: encryption.kms_key_id.clone(),
                    decrypted_cache_max_ttl: encryption.decrypted_cache_max_ttl,
                    audit_decrypts: match encryption.audit_decrypts.as_str() {
                        "always" => core_platform::encryption::AuditDecrypts::Always,
                        _ => core_platform::encryption::AuditDecrypts::CacheMiss,
                    },
                    log_invoice_payload_decrypts: encryption.log_invoice_payload_decrypts,
                    ..core_platform::encryption::EncryptionRules::default()
                };

                Ok::<_, laravel::Error>(core_platform::encryption::EnvelopeEncryptionService::new(
                    core_platform::encryption::LocalDekClient::new(encryption.app_key.as_bytes()),
                    core_platform::encryption::DecryptedValueCache::default(),
                    rules,
                ))
            });

            // `config/domains.php`: the kernel's module taxonomy. The boilerplate fork ships
            // no product domain, so the registry is `PLATFORM_CORE` alone.
            app.singleton(async |_| {
                let mut raw = std::collections::BTreeMap::new();
                for name in core_platform::domain::PLATFORM_CORE {
                    raw.insert(
                        name.to_owned(),
                        std::collections::BTreeMap::from([("kind".to_owned(), "core".to_owned())]),
                    );
                }

                Ok::<_, laravel::Error>(core_platform::domain::DomainManager::from_config(&raw))
            });
        })
        .with_providers(|providers| {
            providers.add(core_platform::PlatformServiceProvider);
            providers.add(core_navigation::NavigationServiceProvider);
            providers.add(core_notification::NotificationServiceProvider);
            providers.add(core_audit::AuditServiceProvider);
            providers.add(core_billing::BillingServiceProvider);
            providers.add(core_ai::AiServiceProvider);
            providers.add(ApiErrorsProvider);
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_middleware(|middleware, _| {
            // The framework's outer CORS layer stamps `Access-Control-Allow-Credentials` on
            // every answer, `Origin` or not; this global step drops what PHP never sends.
            middleware.append(normalize_cors);

            // The marker gates the public API surface before any handler runs; webhooks stay
            // reachable so their own signature decides.
            middleware.api(|group| {
                // Prepended in reverse: the last prepend runs first. The marker rejects before
                // any handler; the locale is resolved before a handler renders a message.
                group.prepend(set_locale);
                group.prepend(require_spa_request_header);
            });
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                // PHP mounts the versioned API at `/api/v1`, which the route file owns. The
                // `routes` group keeps the seeded `/api` fallback out of the way; the `api`
                // middleware group still gates every request.
                .routes(routes::api::routes)
                .api_prefix("")
                .health("/up");
        })
}

pub fn create() -> Application {
    configure().create()
}
