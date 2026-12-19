//! StatusNotifierWatcher implementation
//!
//! The watcher is responsible for tracking all registered StatusNotifierItems and hosts.
//! It implements the org.kde.StatusNotifierWatcher D-Bus interface.

use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::RwLock;
use zbus::connection::Connection;
use zbus::fdo::DBusProxy;
use zbus::interface;
use zbus::message::Header;
use zbus::names::WellKnownName;
use zbus::object_server::SignalEmitter;

use crate::dbus::{WATCHER_BUS_NAME, WATCHER_OBJECT_PATH};

/// Internal state for the watcher
pub struct WatcherState {
    /// Registered StatusNotifierItem service names
    pub registered_items: RwLock<HashSet<String>>,
    /// Whether at least one host is registered
    pub host_registered: RwLock<bool>,
    /// Registered host names (for tracking)
    pub registered_hosts: RwLock<HashSet<String>>,
}

impl WatcherState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            registered_items: RwLock::new(HashSet::new()),
            host_registered: RwLock::new(false),
            registered_hosts: RwLock::new(HashSet::new()),
        })
    }
}

impl Default for WatcherState {
    fn default() -> Self {
        Self {
            registered_items: RwLock::new(HashSet::new()),
            host_registered: RwLock::new(false),
            registered_hosts: RwLock::new(HashSet::new()),
        }
    }
}

/// StatusNotifierWatcher D-Bus interface implementation
pub struct StatusNotifierWatcher {
    state: Arc<WatcherState>,
}

impl StatusNotifierWatcher {
    pub fn new(state: Arc<WatcherState>) -> Self {
        Self { state }
    }
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl StatusNotifierWatcher {
    /// Register a StatusNotifierItem
    ///
    /// The service parameter can be either:
    /// - A full bus name (e.g., "org.kde.StatusNotifierItem-1234-1")
    /// - An object path (e.g., "/org/ayatana/NotificationItem/steam")
    ///
    /// In the second case, we use the message sender's unique bus name.
    async fn register_status_notifier_item(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: &str,
    ) -> zbus::fdo::Result<()> {
        let full_service = if service.starts_with('/') {
            // Object path style - use sender's bus name
            if let Some(sender) = header.sender() {
                format!("{}:{}", sender, service)
            } else {
                return Err(zbus::fdo::Error::InvalidArgs(
                    "Could not determine sender".to_string(),
                ));
            }
        } else {
            // Full bus name style
            service.to_string()
        };

        let is_new = {
            let mut items = self.state.registered_items.write().await;
            items.insert(full_service.clone())
        };

        if is_new {
            tracing::info!("Registering StatusNotifierItem: {}", full_service);
            // Emit signal only on first registration.
            Self::status_notifier_item_registered(&emitter, &full_service).await?;
        } else {
            tracing::debug!(
                "Ignoring duplicate StatusNotifierItem registration: {}",
                full_service
            );
        }

        Ok(())
    }

    /// Register a StatusNotifierHost
    async fn register_status_notifier_host(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        service: &str,
    ) -> zbus::fdo::Result<()> {
        tracing::info!("Registering StatusNotifierHost: {}", service);

        {
            let mut hosts = self.state.registered_hosts.write().await;
            hosts.insert(service.to_string());
        }

        {
            let mut host_registered = self.state.host_registered.write().await;
            *host_registered = true;
        }

        Self::status_notifier_host_registered(&emitter).await?;

        Ok(())
    }

    /// Get all registered StatusNotifierItems
    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        let items = self.state.registered_items.read().await;
        items.iter().cloned().collect()
    }

    /// Check if at least one host is registered
    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        *self.state.host_registered.read().await
    }

    /// Protocol version
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    /// Signal emitted when a new item is registered
    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    /// Signal emitted when an item is unregistered
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    /// Signal emitted when a host is registered
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// Signal emitted when a host is unregistered
    #[zbus(signal)]
    async fn status_notifier_host_unregistered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Check if an external watcher already exists on the session bus
pub async fn external_watcher_exists(connection: &Connection) -> bool {
    let dbus = DBusProxy::new(connection).await.ok();
    if let Some(proxy) = dbus {
        proxy
            .name_has_owner(WATCHER_BUS_NAME.try_into().unwrap())
            .await
            .unwrap_or(false)
    } else {
        false
    }
}

/// Start our own StatusNotifierWatcher if no external one exists
pub async fn start_watcher(
    connection: &Connection,
    state: Arc<WatcherState>,
) -> anyhow::Result<bool> {
    if external_watcher_exists(connection).await {
        tracing::info!("External StatusNotifierWatcher found, not starting our own");
        return Ok(false);
    }

    tracing::info!("No external watcher found, starting our own");

    // Register the watcher interface
    let watcher = StatusNotifierWatcher::new(state);
    connection
        .object_server()
        .at(WATCHER_OBJECT_PATH, watcher)
        .await?;

    // Request the well-known name
    let bus_name: WellKnownName = WATCHER_BUS_NAME.try_into()?;
    connection.request_name(bus_name).await?;

    Ok(true)
}

/// Does a registered service string belong to the given D-Bus name
/// owner? Registrations are stored either as the bus name itself
/// ("org.kde.StatusNotifierItem-1234-1", ":1.75") or as the bus name
/// plus an object path (":1.75:/StatusNotifierItem",
/// ":1.75/StatusNotifierItem", "org.kde...-1:/StatusNotifierItem").
pub fn service_owned_by(service: &str, owner: &str) -> bool {
    if service == owner {
        return true;
    }
    match service.strip_prefix(owner) {
        Some(rest) => rest.starts_with('/') || rest.starts_with(':'),
        None => false,
    }
}

/// Remove every registration belonging to `owner` from watcher state.
/// Returns the removed service strings. Pure state cleanup (no D-Bus
/// signals) so it can be unit-tested and reused.
pub async fn remove_items_for_owner(state: &WatcherState, owner: &str) -> Vec<String> {
    let mut items = state.registered_items.write().await;
    let removed: Vec<String> = items
        .iter()
        .filter(|s| service_owned_by(s, owner))
        .cloned()
        .collect();
    for service in &removed {
        items.remove(service);
    }
    removed
}

/// Remove a vanished host from watcher state and refresh the
/// host-registered flag. Returns true if a host was removed.
pub async fn remove_host(state: &WatcherState, owner: &str) -> bool {
    let removed = {
        let mut hosts = state.registered_hosts.write().await;
        hosts.remove(owner)
    };
    if removed {
        let hosts = state.registered_hosts.read().await;
        let mut flag = state.host_registered.write().await;
        *flag = !hosts.is_empty();
    }
    removed
}

async fn emit_item_unregistered(connection: &Connection, service: &str) -> anyhow::Result<()> {
    let interface_ref = connection
        .object_server()
        .interface::<_, StatusNotifierWatcher>(WATCHER_OBJECT_PATH)
        .await?;
    StatusNotifierWatcher::status_notifier_item_unregistered(
        interface_ref.signal_emitter(),
        service,
    )
    .await?;
    Ok(())
}

async fn emit_host_unregistered(connection: &Connection) -> anyhow::Result<()> {
    let interface_ref = connection
        .object_server()
        .interface::<_, StatusNotifierWatcher>(WATCHER_OBJECT_PATH)
        .await?;
    StatusNotifierWatcher::status_notifier_host_unregistered(interface_ref.signal_emitter())
        .await?;
    Ok(())
}

/// Handle item unregistration (called when D-Bus name vanishes)
pub async fn handle_item_unregistered(
    state: &WatcherState,
    connection: &Connection,
    service: &str,
) -> anyhow::Result<()> {
    let removed = {
        let mut items = state.registered_items.write().await;
        items.remove(service)
    };

    if removed {
        tracing::info!("StatusNotifierItem unregistered: {}", service);
        emit_item_unregistered(connection, service).await?;
    }

    Ok(())
}

/// Unregister everything owned by a vanished D-Bus name: remove the
/// matching item registrations (and a matching host, if any) from
/// watcher state and emit StatusNotifierItemUnregistered for each
/// removed item (plus StatusNotifierHostUnregistered for a host).
/// Signal emission failures (e.g. an external watcher owns the name,
/// so we serve no watcher interface) are logged, not fatal: the state
/// cleanup — which is what lets the same service re-register later —
/// has already happened.
pub async fn unregister_owner(
    state: &WatcherState,
    connection: &Connection,
    owner: &str,
) -> Vec<String> {
    let removed = remove_items_for_owner(state, owner).await;
    for service in &removed {
        tracing::info!("StatusNotifierItem unregistered (owner vanished): {}", service);
        if let Err(e) = emit_item_unregistered(connection, service).await {
            tracing::debug!("Could not emit unregistration for {}: {}", service, e);
        }
    }

    if remove_host(state, owner).await {
        tracing::info!("StatusNotifierHost unregistered (owner vanished): {}", owner);
        if let Err(e) = emit_host_unregistered(connection).await {
            tracing::debug!("Could not emit host unregistration for {}: {}", owner, e);
        }
    }

    removed
}

/// Watch D-Bus name-owner changes and unregister everything belonging
/// to a name that loses its owner. This is the watcher-state half of
/// disappearance handling; the host cache half lives in
/// `crate::host::watch_name_changes`. Spawns its own task.
pub async fn watch_name_owner_changes(
    connection: Connection,
    state: Arc<WatcherState>,
) -> anyhow::Result<()> {
    use futures::StreamExt;

    let dbus = DBusProxy::new(&connection).await?;
    let mut name_owner_changed = dbus.receive_name_owner_changed().await?;

    tokio::spawn(async move {
        while let Some(signal) = name_owner_changed.next().await {
            if let Ok(args) = signal.args() {
                let vanished = args.new_owner.is_none()
                    || args
                        .new_owner
                        .as_ref()
                        .map(|s| s.is_empty())
                        .unwrap_or(true);
                if vanished {
                    let name = args.name.to_string();
                    let removed = unregister_owner(&state, &connection, &name).await;
                    if !removed.is_empty() {
                        tracing::info!(
                            "D-Bus name vanished: {}, unregistered {} watcher item(s)",
                            name,
                            removed.len()
                        );
                    }
                }
            }
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_by_exact_and_path_forms() {
        assert!(service_owned_by(":1.75", ":1.75"));
        assert!(service_owned_by(":1.75:/StatusNotifierItem", ":1.75"));
        assert!(service_owned_by(":1.75/StatusNotifierItem", ":1.75"));
        assert!(service_owned_by(
            "org.kde.StatusNotifierItem-1234-1",
            "org.kde.StatusNotifierItem-1234-1"
        ));
        assert!(service_owned_by(
            "org.kde.StatusNotifierItem-1234-1:/StatusNotifierItem",
            "org.kde.StatusNotifierItem-1234-1"
        ));
    }

    #[test]
    fn owned_by_rejects_prefix_lookalikes() {
        // ":1.7" must not claim ":1.75"'s items and vice versa.
        assert!(!service_owned_by(":1.75/StatusNotifierItem", ":1.7"));
        assert!(!service_owned_by(":1.7/StatusNotifierItem", ":1.75"));
        assert!(!service_owned_by(
            "org.kde.StatusNotifierItem-1234-12",
            "org.kde.StatusNotifierItem-1234-1"
        ));
        assert!(!service_owned_by("org.other.Item", ":1.75"));
    }

    #[tokio::test]
    async fn remove_items_for_owner_allows_reregistration() {
        let state = WatcherState::new();
        {
            let mut items = state.registered_items.write().await;
            items.insert(":1.75:/StatusNotifierItem".to_string());
            items.insert("org.kde.StatusNotifierItem-9-1".to_string());
            items.insert(":1.99/StatusNotifierItem".to_string());
        }

        let removed = remove_items_for_owner(&state, ":1.75").await;
        assert_eq!(removed, vec![":1.75:/StatusNotifierItem".to_string()]);

        let items = state.registered_items.read().await;
        assert_eq!(items.len(), 2);
        assert!(!items.contains(":1.75:/StatusNotifierItem"));
        drop(items);

        // The same service can register again as new after cleanup.
        let mut items = state.registered_items.write().await;
        assert!(items.insert(":1.75:/StatusNotifierItem".to_string()));
    }
}
