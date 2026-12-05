// runtime.rs — read-only external process reader for the live game (Windows).
// Read-only by construction: OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION),
// ReadProcessMemory for reads, no allocation / no writes / no injection in this module.

pub type Res<T> = Result<T, String>;

pub struct ModuleInfo {
    pub name: String,
    pub path: String,
    pub base: u64,
    pub size: u32,
}

#[cfg(windows)]
mod imp {
    use super::{ModuleInfo, Res};

    const PROCESS_VM_READ: u32 = 0x0010;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
    const INVALID_HANDLE_VALUE: isize = -1i64 as isize;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct ModuleEntry32W {
        dw_size: u32,
        th32_module_id: u32,
        th32_process_id: u32,
        glblcnt_usage: u32,
        proccnt_usage: u32,
        mod_base_addr: *mut u8,
        mod_base_size: u32,
        h_module: isize,
        sz_module: [u16; 256],
        sz_exe_path: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn ReadProcessMemory(
            h: isize,
            base: *const u8,
            buf: *mut u8,
            size: usize,
            read: *mut usize,
        ) -> i32;
        fn CloseHandle(h: isize) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snap: isize, pe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snap: isize, pe: *mut ProcessEntry32W) -> i32;
        fn Module32FirstW(snap: isize, me: *mut ModuleEntry32W) -> i32;
        fn Module32NextW(snap: isize, me: *mut ModuleEntry32W) -> i32;
    }

    fn from_wide(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    pub struct Process {
        handle: isize,
        pub pid: u32,
    }

    impl Process {
        pub fn open(name: &str) -> Res<Process> {
            let pid = find_pid(name)?;
            let handle = unsafe {
                OpenProcess(
                    PROCESS_VM_READ | PROCESS_QUERY_INFORMATION,
                    0,
                    pid,
                )
            };
            if handle == 0 || handle == INVALID_HANDLE_VALUE {
                return Err(format!(
                    "OpenProcess failed for pid {pid} (err {}). Try running elevated.",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Process { handle, pid })
        }

        pub fn modules(&self) -> Res<Vec<ModuleInfo>> {
            let snap = unsafe {
                CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, self.pid)
            };
            if snap == INVALID_HANDLE_VALUE {
                return Err("CreateToolhelp32Snapshot(modules) failed".into());
            }
            let mut me: ModuleEntry32W = unsafe { std::mem::zeroed() };
            me.dw_size = std::mem::size_of::<ModuleEntry32W>() as u32;
            let mut out = Vec::new();
            let mut ok = unsafe { Module32FirstW(snap, &mut me) } != 0;
            while ok {
                out.push(ModuleInfo {
                    name: from_wide(&me.sz_module),
                    path: from_wide(&me.sz_exe_path),
                    base: me.mod_base_addr as u64,
                    size: me.mod_base_size,
                });
                ok = unsafe { Module32NextW(snap, &mut me) } != 0;
            }
            unsafe { CloseHandle(snap) };
            Ok(out)
        }

        pub fn module(&self, name: &str) -> Res<ModuleInfo> {
            let want = name.to_ascii_lowercase();
            self.modules()?
                .into_iter()
                .find(|m| m.name.to_ascii_lowercase() == want)
                .ok_or_else(|| format!("module {name} not loaded"))
        }

        pub fn read(&self, addr: u64, size: usize) -> Res<Vec<u8>> {
            let mut buf = vec![0u8; size];
            let mut got = 0usize;
            let ok = unsafe {
                ReadProcessMemory(
                    self.handle,
                    addr as *const u8,
                    buf.as_mut_ptr(),
                    size,
                    &mut got,
                )
            };
            if ok == 0 {
                return Err(format!(
                    "ReadProcessMemory @0x{addr:X} failed (err {})",
                    std::io::Error::last_os_error()
                ));
            }
            buf.truncate(got);
            Ok(buf)
        }

        pub fn u32(&self, addr: u64) -> Res<u32> {
            let b = self.read(addr, 4)?;
            let arr: [u8; 4] = b
                .get(..4)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| format!("short read @0x{addr:X}: {} of 4 bytes", b.len()))?;
            Ok(u32::from_le_bytes(arr))
        }

        pub fn u64(&self, addr: u64) -> Res<u64> {
            let b = self.read(addr, 8)?;
            let arr: [u8; 8] = b
                .get(..8)
                .and_then(|s| s.try_into().ok())
                .ok_or_else(|| format!("short read @0x{addr:X}: {} of 8 bytes", b.len()))?;
            Ok(u64::from_le_bytes(arr))
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.handle) };
        }
    }

    fn find_pid(exe: &str) -> Res<u32> {
        let want = exe.to_ascii_lowercase();
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return Err("CreateToolhelp32Snapshot(processes) failed".into());
        }
        let mut pe: ProcessEntry32W = unsafe { std::mem::zeroed() };
        pe.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut out = None;
        let mut ok = unsafe { Process32FirstW(snap, &mut pe) } != 0;
        while ok {
            if from_wide(&pe.sz_exe_file).to_ascii_lowercase() == want {
                out = Some(pe.th32_process_id);
                break;
            }
            ok = unsafe { Process32NextW(snap, &mut pe) } != 0;
        }
        unsafe { CloseHandle(snap) };
        out.ok_or_else(|| format!("process {exe} not running"))
    }
}

#[cfg(windows)]
pub use imp::Process;

#[cfg(not(windows))]
pub struct Process;

#[cfg(not(windows))]
impl Process {
    pub fn open(_name: &str) -> Res<Process> {
        Err("runtime reader is Windows-only".into())
    }
}
