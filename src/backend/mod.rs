macro_rules! string_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? } default $default:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Ok(match value.as_str() {
                    $($text => Self::$variant),+,
                    _ => Self::default(),
                })
            }
        }
    };
}

pub mod api;
pub mod autolaunch;
pub mod build_info;
pub mod config;
pub mod file_dialog;
pub mod geo;
pub mod helper;
pub mod hotkeys;
pub mod kernel;
pub mod net;
pub mod profile;
pub mod runtime_config;
pub mod single_instance;
pub mod sysinfo;
pub mod system_proxy;
pub mod touch;
pub mod tray;
pub mod update;
pub mod usage;
pub mod win_util;
pub mod window;

pub fn shutdown() {
    kernel::stop_global();
    hotkeys::shutdown();
    system_proxy::restore_if_applied();
}
