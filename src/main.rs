#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use flash_music::{services, storage};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let services::single_instance::InstanceAcquireResult::Primary {
        guard: _guard,
        rx: _rx,
    } = services::single_instance::acquire_or_forward(&args)
    {
        let state = storage::load_state();
        let _ = state.version;
    }
}
