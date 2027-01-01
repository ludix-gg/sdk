//! One running launcher: a second start hands its arguments to the first (`tauri-plugin-single-instance`).

use tauri::plugin::{Plugin, TauriPlugin};
use tauri::{AppHandle, RunEvent, Runtime};

use crate::channels;

/// The single-instance plugin, built when the app's identifier is known: on Linux it needs a name made from it.
pub(crate) struct SingleStart<R: Runtime>(Option<TauriPlugin<R>>);

impl<R: Runtime> SingleStart<R> {
    pub(crate) fn new() -> Self {
        Self(None)
    }
}

impl<R: Runtime> Plugin<R> for SingleStart<R> {
    fn name(&self) -> &'static str {
        "single-instance"
    }

    fn initialize(
        &mut self,
        app: &AppHandle<R>,
        config: serde_json::Value,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let plugin = self.0.insert(
            tauri_plugin_single_instance::Builder::new()
                .callback(|app, argv, _cwd| {
                    channels::bring_to_front(app);
                    channels::handle_args(app, argv);
                })
                .dbus_id(bus_name(&app.config().identifier))
                .build(),
        );
        plugin.initialize(app, config)
    }

    fn on_event(&mut self, app: &AppHandle<R>, event: &RunEvent) {
        if let Some(plugin) = &mut self.0 {
            plugin.on_event(app, event);
        }
    }
}

/// The app's identifier as a D-Bus name (Linux). No part of one may start with a digit, which an identifier's may
/// (`com.2lanterns.game`): the launcher would not start. Such a part gets a `_`, which no identifier has.
fn bus_name(identifier: &str) -> String {
    identifier
        .split('.')
        .map(|part| {
            if part.starts_with(|c: char| c.is_ascii_digit()) {
                format!("_{part}")
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use super::bus_name;

    #[test]
    fn a_part_that_starts_with_a_digit_gets_an_underscore() {
        assert_eq!(bus_name("com.2lanterns.3d-game"), "com._2lanterns._3d-game");
    }

    #[test]
    fn other_identifiers_stay_as_they_are() {
        for id in ["com.lanternfox.game2", "gg.ludix.demo-launcher", "launcher"] {
            assert_eq!(bus_name(id), id);
        }
    }
}
