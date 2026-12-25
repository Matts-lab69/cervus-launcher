pub mod artwork;
#[cfg(target_os = "linux")]
mod artwork_linux;
pub mod artwork_transport;
pub mod artwork_winhttp_async;
pub mod errors;
pub mod game_size;
pub mod library_store;
pub mod library_toml;
pub mod optibep_diagnostics;
pub mod optibep_import;
pub mod optibep_process;
pub mod paths;
pub mod process_launcher;
pub mod sgdb_key;
pub mod shortcuts;
pub mod steam;
pub mod steam_process;
#[cfg(any(windows, test))]
pub mod steam_startup;
pub mod unity_detection;
pub mod unreal_detection;
pub mod unreal_optimizer;
pub mod web_search;
#[cfg(windows)]
mod windows_job;
