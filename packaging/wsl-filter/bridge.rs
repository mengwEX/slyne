// Linked only into the modified third-party ProxiFyre component.
#[path = "../../src/wsl_owner.rs"]
mod owner;

#[unsafe(no_mangle)]
pub extern "C" fn slyne_wsl_owner(pid: u32) -> i32 {
    std::panic::catch_unwind(|| owner::is_wsl_host(pid)).unwrap_or(false) as i32
}
