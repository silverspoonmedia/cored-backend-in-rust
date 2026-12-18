//! `routes/channels.php`: the single channel-authorization file the framework reads.
//!
//! The kernel's personal channel is host code, so it is declared here; product channels belong
//! to the project that installs the product package, through
//! [`core_platform::broadcasting::ChannelRegistrar`]. A package registers its registrar from its
//! provider's `register` hook (no channel table exists there), and this file drains that list
//! first, then declares the host's own patterns.
//!
//! PHP's callback, `fn ($user, string $id): bool => (string) $user->id === $id`, compares the
//! authenticated user's id to the capture. A guest never reaches a callback — the route's
//! `auth:api` guard answers first, and a callback that extracted `Authenticated<User>` would
//! deny with `403` before the comparison. The port keeps the route's guard, so the callback
//! here receives the signed-in user the guard resolved.

use laravel::broadcast::Channels;

/// `Broadcast::channel('App.Models.User.{id}', ...)` and every package registrar, on the same
/// table so the first matching pattern decides as PHP's callback array does.
pub fn register(channels: &mut Channels) {
    core_platform::broadcasting::apply_registered(channels);

    channels.private("App.Models.User.{id}", |request: laravel::http::Request| async move {
        // PHP's callback compares the authenticated user to the capture. A guest never reaches a
        // callback — the route's `auth:api` guard answers first — so `user` here is the caller's
        // row, and the guard's placeholder stands in for it until F1h.
        let Ok(Some(user)) = request.user::<crate::models::User>().await else {
            return Ok(false);
        };

        let Some(claimed) = request.route("id") else {
            return Ok(false);
        };

        Ok(user.id == claimed)
    });
}
