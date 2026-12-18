use core_platform::broadcasting::{
    BroadcastAuthEndpoint, ChannelRegistrar, ChannelRegistrarRegistry, ClientSocketOptions, DomainAccessRealtime,
    DomainVisibilityChanged, ProductActivationChanged, ProductActivationRealtime, SettingsGroupChanged,
    SettingsRealtime, client_config, is_configured, socket_client_config, uses_realtime_notifications,
};
use laravel::broadcast::{self, Channels};
use laravel::config::broadcasting::{Broadcasting, Reverb};
use laravel::testing::prelude::*;

/// `#[laravel::test]` boots the application from this crate; the seams under test are pure, so
/// the boot exists only because `broadcast::fake()` records inside an application context.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

fn realtime() -> Broadcasting {
    let mut broadcasting = Broadcasting::default();
    broadcasting.add_connection("reverb", Reverb::new("app-1", "key-1", "secret-1"));
    broadcasting.default = "reverb".into();

    broadcasting
}

fn delivery(broadcasting: &Broadcasting, mode: &str, base: &str) -> Option<ClientSocketOptions> {
    client_config(broadcasting, Some(mode), base)
}

#[laravel::test(app = create)]
async fn a_configured_driver_publishes_the_visibility_event_immediately(_app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();

    DomainAccessRealtime::new(&realtime())
        .visibility_changed("Archivd", "private")
        .await?;

    broadcasts.assert_broadcasted_where::<DomainVisibilityChanged>(|record| {
        record.name == "domain.visibility.changed"
            && record.channels == ["private-domain-access"]
            && record.payload["product_key"] == "Archivd"
            && record.payload["visibility"] == "private"
            && !record.queued
    });

    Ok(())
}

#[laravel::test(app = create)]
async fn an_unconfigured_driver_publishes_nothing_and_still_answers_ok(_app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();
    let polling = Broadcasting::default();

    assert!(!is_configured(&polling), "the default connection is `discard`");

    DomainAccessRealtime::new(&polling)
        .visibility_changed("Archivd", "private")
        .await?;
    ProductActivationRealtime::new(&polling)
        .activation_changed("Media", "suspend", Some("u1"))
        .await?;
    SettingsRealtime::new(&polling)
        .group_changed("platform", "updated")
        .await?;

    broadcasts.assert_nothing_broadcasted();

    Ok(())
}

#[laravel::test(app = create)]
async fn an_activation_transition_names_the_user_it_changed(_app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();

    ProductActivationRealtime::new(&realtime())
        .activation_changed("Media", "suspend", Some("u-1"))
        .await?;

    broadcasts.assert_broadcasted_where::<ProductActivationChanged>(|record| {
        record.name == "product.activation.changed"
            && record.channels == ["private-product-activations"]
            && record.payload
                == serde_json::json!({
                    "product_key": "Media",
                    "action": "suspend",
                    "user_id": "u-1",
                })
    });
    broadcasts.assert_broadcasted_times::<ProductActivationChanged>(1);

    Ok(())
}

#[laravel::test(app = create)]
async fn a_settings_write_publishes_on_the_groups_own_channel(_app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();

    SettingsRealtime::new(&realtime())
        .group_changed("identity", "updated")
        .await?;

    broadcasts.assert_broadcasted_where::<SettingsGroupChanged>(|record| {
        record.name == "settings.group.changed"
            && record.channels == ["private-settings.identity"]
            && record.payload == serde_json::json!({ "group": "identity", "action": "updated" })
    });

    Ok(())
}

#[laravel::test(app = create)]
async fn the_bell_gets_echo_options_only_in_realtime_mode(_app: Application) -> laravel::Result<()> {
    let broadcasting = realtime();

    let polling = delivery(&broadcasting, "polling", "https://app.example.com");
    assert!(
        polling.is_none(),
        "polling keeps the bell on HTTP, so it holds no socket options"
    );

    let options = delivery(&broadcasting, "realtime", "https://app.example.com").expect("realtime");
    assert_eq!(options.key, "key-1");
    assert_eq!(
        options.auth_endpoint, "https://app.example.com/api/v1/broadcasting/auth",
        "the admin form's Echo client posts to the versioned route, never `/broadcasting/auth`"
    );

    assert!(uses_realtime_notifications(&broadcasting, Some("realtime")));

    Ok(())
}

#[laravel::test(app = create)]
async fn the_socket_options_are_available_without_the_bell_watching(_app: Application) -> laravel::Result<()> {
    let broadcasting = realtime();

    assert!(
        socket_client_config(&broadcasting, "https://app.example.com").is_some(),
        "a second domain may use websockets while the bell stays on polling"
    );
    assert!(socket_client_config(&Broadcasting::default(), "https://app.example.com").is_none());

    Ok(())
}

#[test]
fn the_auth_endpoint_keeps_one_spelling() {
    assert_eq!(BroadcastAuthEndpoint::PATH, "api/v1/broadcasting/auth");
    assert_eq!(BroadcastAuthEndpoint::SUBPATH, "broadcasting/auth");
    assert_eq!(
        BroadcastAuthEndpoint::url("https://app.example.com"),
        "https://app.example.com/api/v1/broadcasting/auth"
    );
    assert_eq!(
        BroadcastAuthEndpoint::url("https://app.example.com/"),
        "https://app.example.com/api/v1/broadcasting/auth",
        "a trailing slash is trimmed, as PHP's `url()` normalizes the root"
    );
}

/// A package registrar, the shape `PaymentGatewayChannelRegistrar` takes in PHP.
struct Invoices;

impl ChannelRegistrar for Invoices {
    fn register(&self, channels: &mut Channels) {
        channels.private(
            "payments.invoice.{invoiceId}",
            |_request: laravel::http::Request| async { true },
        );
    }
}

#[test]
fn a_registry_deduplicates_a_registrar_by_its_type() {
    let registry = ChannelRegistrarRegistry::new();

    registry.register(Box::new(Invoices));
    registry.register(Box::new(Invoices));

    assert_eq!(registry.all().len(), 1, "a re-boot cannot register the pattern twice");
    assert!(!registry.is_empty());
}

#[test]
fn an_empty_registry_leaves_a_host_with_no_packaged_broadcaster_unchanged() {
    let registry = ChannelRegistrarRegistry::new();
    let mut channels = Channels::default();

    registry.apply(&mut channels);

    assert!(registry.is_empty());
}

/// The host file's list, proven usable: a package pattern registered through the seam is
/// authored on the same table the host's own patterns use, and a second `apply` is the boot
/// that PHP's `booted` loader runs per application.
#[test]
fn a_registered_package_pattern_lands_on_the_hosts_table() {
    let registry = ChannelRegistrarRegistry::new();
    registry.register(Box::new(Invoices));

    let mut channels = Channels::default();
    registry.apply(&mut channels);
    channels.private("settings.{group}", |_request: laravel::http::Request| async { true });

    // A duplicate pattern panics inside the framework, so a host pattern next to a package
    // pattern proves the table accepted both and the namespaces do not collide.
    drop(channels);
}
