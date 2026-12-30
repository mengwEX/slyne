// Linked only into the modified third-party ProxiFyre component.
#[path = "../../src/wsl_owner.rs"]
mod owner;

#[unsafe(no_mangle)]
pub extern "C" fn slyne_wsl_owner(pid: u32) -> i32 {
    std::panic::catch_unwind(|| owner::is_wsl_host(pid)).unwrap_or(false) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn slyne_wsl_redirected() {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
        fn SetEvent(handle: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    let name = NAME.get_or_init(|| owner::PROBE_EVENT.encode_utf16().chain(Some(0)).collect());
    // EVENT_MODIFY_STATE. Never create a persistent notification or poll.
    unsafe {
        let handle = OpenEventW(0x0002, 0, name.as_ptr());
        if !handle.is_null() {
            SetEvent(handle);
            CloseHandle(handle);
        }
    }
}
