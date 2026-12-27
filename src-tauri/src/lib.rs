mod app;
mod config_tx;
mod ipc;
mod runstate;
mod state_store;
mod system_command;

pub fn run() {
    crate::app::run()
}
