use laravel::prelude::*;

use core_platform::localization::FALLBACK;
use core_platform::settings::Incoming;

/// `AdminSettingsController`: the groups list, one group's presented values, and its write.
///
/// The handlers below are the oracle's interim answer, not a port. PHP needs `auth:api` and
/// the `view settings` / `manage settings` permissions, and neither exists until F1g/F1h land
/// the RBAC cache and the JWT guard. Every route is registered on day one — the route lock
/// proves the surface is accounted for — and the placeholder guard answers a guest the
/// oracle's `401` before a handler runs.
///
/// So each body refuses where PHP would have a reader to ask. The body it grows into is
/// spelled beside each handler; what needs no user is already the port's (the group lookup
/// and the payload shape), so the swap is one edit per handler once the reader exists.
///
/// Ported body: authorize `view settings` for the reader, then
/// `success(['groups' => $settings->groups()], __('settings.groups_success'))` — the catalog's
/// `groups()`, in registry order.
pub async fn index() -> laravel::Result<Json<serde_json::Value>> {
    Err(laravel::abort(403))
}

/// `show($group)`: `404` for a group the catalog does not name, else its presented rows.
///
/// Ported body: authorize `view settings`, then `success(['group' => $group, 'settings' =>
/// $settings->presentGroup($group)], __('settings.show_success'))`.
pub async fn show() -> laravel::Result<Json<serde_json::Value>> {
    Err(laravel::abort(403))
}

/// `update($group)`: an unknown group is `404` before validation, then the payload's rules,
/// the write, the realtime ping, and the fresh group back.
///
/// Ported body: authorize `manage settings` (the request's `authorize()`), `404` the group,
/// `validate_group`, `SettingsService::update_group`, then `SettingsRealtime::groupChanged`.
pub async fn update() -> laravel::Result<Json<serde_json::Value>> {
    Err(laravel::abort(403))
}

/// `__('settings.unknown_group', ['group' => $group])`, answered `404` exactly as PHP does.
#[allow(dead_code)]
fn not_a_group(group: &str, locale: &str) -> laravel::Error {
    let message =
        core_platform::localization::get_with(locale, "settings.unknown_group", &[(":group", group.to_owned())]);

    core_platform::support::envelope::error_of(message, 404, None)
}

/// `settingsPayload()`: what `UpdateSettingsGroupRequest` hands the service after
/// `prepareForValidation()` aliased a dotted key and split an array setting.
#[allow(dead_code)]
fn settings_payload(group: &str, input: &Incoming) -> Vec<(String, serde_json::Value)> {
    let mut input = input.clone();

    core_platform::settings::alias(&mut input, group);
    core_platform::settings::normalize_arrays(&mut input, group);

    core_platform::settings::payload_for(group, &input)
        .into_iter()
        .map(|field| (field.key, field.value))
        .collect()
}

const _: &str = FALLBACK;
