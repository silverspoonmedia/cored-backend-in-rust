//! `App\Support\Broadcasting\{Contracts\ChannelRegistrar, ChannelRegistrarRegistry}`.
//!
//! `routes/channels.php` is the single authorization file the framework reads, but the
//! channels themselves belong to the domain that publishes on them. A packaged domain
//! registers its channels from its own provider through [`ChannelRegistrar`], so the host
//! file never imports a package model just to answer "may this socket subscribe?".
//!
//! PHP stores class strings and resolves them with `app()` inside the framework's `booted`
//! channel loader. A provider's Rust `register` hook has no channel table to hand, so the
//! registry is process-wide and the host's channel file drains it while building [`Channels`].
//! Registration is idempotent per registrar type, so re-booting a test application cannot
//! register a pattern twice (which the framework panics on).

use std::sync::RwLock;

use laravel::broadcast::Channels;

/// Kernel-owned seam for package-owned broadcast channels.
pub trait ChannelRegistrar: Send + Sync + 'static {
    /// Declare this package's channels on the host's authorization table.
    fn register(&self, channels: &mut Channels);

    /// The registrar's own name, so the registry can deduplicate one registration.
    fn name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
}

/// `ChannelRegistrarRegistry`: the kernel-held list of package registrars.
///
/// Empty by default — a host with no packaged broadcaster behaves exactly as before.
#[derive(Default)]
pub struct ChannelRegistrarRegistry {
    registrars: RwLock<Vec<Box<dyn ChannelRegistrar>>>,
}

impl std::fmt::Debug for ChannelRegistrarRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChannelRegistrarRegistry")
            .field("registrars", &self.all())
            .finish()
    }
}

impl ChannelRegistrarRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// `register($registrar)`: append one registrar. Registering the same type twice is a
    /// no-op, so the list survives a re-boot without duplicating a channel pattern.
    pub fn register(&self, registrar: Box<dyn ChannelRegistrar>) {
        let Ok(mut registrars) = self.registrars.write() else {
            return;
        };

        if registrars.iter().any(|existing| existing.name() == registrar.name()) {
            return;
        }

        registrars.push(registrar);
    }

    /// `all()`: every registrar's name, in registration order.
    pub fn all(&self) -> Vec<&'static str> {
        self.registrars
            .read()
            .map(|registrars| registrars.iter().map(|registrar| registrar.name()).collect())
            .unwrap_or_default()
    }

    /// Run every registrar against the host's table. The host channel file calls this before
    /// registering its own patterns; the first matching pattern decides, exactly as PHP's
    /// array of callbacks does.
    pub fn apply(&self, channels: &mut Channels) {
        let Ok(registrars) = self.registrars.read() else {
            return;
        };

        for registrar in registrars.iter() {
            registrar.register(channels);
        }
    }

    pub fn len(&self) -> usize {
        self.registrars.read().map(|registrars| registrars.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

static REGISTRARS: RwLock<Vec<Box<dyn ChannelRegistrar>>> = RwLock::new(Vec::new());

/// The process-wide registry a provider's `register` hook can reach without the container's
/// channel table. Same rules as [`ChannelRegistrarRegistry::register`].
pub fn register(registrar: Box<dyn ChannelRegistrar>) {
    let Ok(mut registrars) = REGISTRARS.write() else {
        return;
    };

    if registrars.iter().any(|existing| existing.name() == registrar.name()) {
        return;
    }

    registrars.push(registrar);
}

/// Run every registered registrar against `channels`. Called once from the host channel file.
pub fn apply(channels: &mut Channels) {
    let Ok(registrars) = REGISTRARS.read() else {
        return;
    };

    for registrar in registrars.iter() {
        registrar.register(channels);
    }
}

/// The registered types, for a diagnostic readout.
pub fn registered() -> Vec<&'static str> {
    REGISTRARS
        .read()
        .map(|registrars| registrars.iter().map(|registrar| registrar.name()).collect())
        .unwrap_or_default()
}
