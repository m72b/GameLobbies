// Windows side of folder watching. `DirWatch` runs ReadDirectoryChangesW on one folder tree in its
// own thread and waits on two events, so it uses no processor time while nothing changes; dropping
// it cancels the read and closes the folder handle. A read that returns no data (or
// ERROR_NOTIFY_ENUM_DIR) means Windows dropped changes: it is reported as `Batch::Lost`. Any other
// failure is reported once as `Batch::Failed` and the thread ends. Drives are checked by letter and
// by the bus of their disk only; nothing here reads a folder or a file's contents.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Added,
    Removed,
    Modified,
    RenamedFrom,
    RenamedTo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Batch {
    Changes(Vec<(Action, String)>),
    Lost,
    Failed(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Missing,
    Fixed,
    Removable,
    Network,
    Other,
}

pub const BUFFER_BYTES: usize = 64 * 1024;

pub fn parse_notifications(data: &[u8]) -> Vec<(Action, String)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    while let (Some(next), Some(action), Some(len)) =
        (word(offset), word(offset + 4), word(offset + 8))
    {
        let start = offset + 12;
        let Some(raw) = data.get(start..start + len as usize) else {
            break;
        };
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let name = String::from_utf16_lossy(&units);
        let action = match action {
            1 => Some(Action::Added),
            2 => Some(Action::Removed),
            3 => Some(Action::Modified),
            4 => Some(Action::RenamedFrom),
            5 => Some(Action::RenamedTo),
            _ => None,
        };
        if let Some(action) = action.filter(|_| !name.is_empty()) {
            out.push((action, name));
        }
        if next == 0 {
            break;
        }
        offset += next as usize;
    }
    out
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_NOTIFY_ENUM_DIR, ERROR_PATH_NOT_FOUND,
        ERROR_SHARING_VIOLATION, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetDriveTypeW, GetLogicalDrives, ReadDirectoryChangesW,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
        FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct Handle(HANDLE);
    // SAFETY: a kernel handle value can be used and closed from any thread.
    unsafe impl Send for Handle {}
    unsafe impl Sync for Handle {}

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn event() -> std::io::Result<Handle> {
        let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if h.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Handle(h))
    }

    pub struct DirWatch {
        stop: std::sync::Arc<Handle>,
        thread: Option<JoinHandle<()>>,
    }

    impl DirWatch {
        pub fn start(
            dir: &Path,
            buffer_bytes: usize,
            mut sink: impl FnMut(Batch) + Send + 'static,
        ) -> std::io::Result<Self> {
            let name = wide(dir);
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    FILE_LIST_DIRECTORY,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(std::io::Error::last_os_error());
            }
            let dir_handle = Handle(handle);
            let io = event()?;
            let stop = std::sync::Arc::new(event()?);
            let stop_for_thread = stop.clone();
            let words = buffer_bytes.max(1024) / 4;
            let path = dir.to_path_buf();
            let thread = std::thread::Builder::new()
                .name("folder-watch".into())
                .spawn(move || {
                    read_loop(&path, &dir_handle, &io, &stop_for_thread, words, &mut sink);
                })?;
            Ok(Self {
                stop,
                thread: Some(thread),
            })
        }
    }

    impl Drop for DirWatch {
        fn drop(&mut self) {
            unsafe {
                SetEvent(self.stop.0);
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn read_loop(
        path: &Path,
        dir: &Handle,
        io: &Handle,
        stop: &Handle,
        words: usize,
        sink: &mut dyn FnMut(Batch),
    ) {
        const FILTER: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let mut buffer: Vec<u32> = vec![0; words];
        let mut ready: Option<Vec<u8>> = None;
        loop {
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = io.0;
            unsafe {
                ResetEvent(io.0);
            }
            let started = unsafe {
                ReadDirectoryChangesW(
                    dir.0,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * 4) as u32,
                    1,
                    FILTER,
                    std::ptr::null_mut(),
                    &mut overlapped,
                    None,
                )
            };
            if started == 0 {
                let code = unsafe { GetLastError() };
                if let Some(data) = ready.take() {
                    sink(Batch::Changes(parse_notifications(&data)));
                }
                sink(Batch::Failed(code));
                return;
            }
            if let Some(data) = ready.take() {
                let changes = parse_notifications(&data);
                if !changes.is_empty() {
                    sink(Batch::Changes(changes));
                }
            }
            let handles = [io.0, stop.0];
            let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
            let mut bytes = 0u32;
            if woke != WAIT_OBJECT_0 {
                let code = unsafe { GetLastError() };
                unsafe {
                    CancelIoEx(dir.0, &overlapped);
                    GetOverlappedResult(dir.0, &overlapped, &mut bytes, 1);
                }
                if woke != WAIT_OBJECT_0 + 1 {
                    sink(Batch::Failed(code));
                }
                return;
            }
            let lost = if unsafe { GetOverlappedResult(dir.0, &overlapped, &mut bytes, 0) } == 0 {
                let code = unsafe { GetLastError() };
                if code != ERROR_NOTIFY_ENUM_DIR {
                    sink(Batch::Failed(code));
                    return;
                }
                true
            } else {
                bytes == 0
            };
            if lost {
                sink(Batch::Lost);
                if !path.is_dir() {
                    sink(Batch::Failed(ERROR_PATH_NOT_FOUND));
                    return;
                }
                continue;
            }
            let len = (bytes as usize).min(buffer.len() * 4);
            // SAFETY: the buffer is `words * 4` initialised bytes and `len` is within it.
            let data = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), len) };
            ready = Some(data.to_vec());
        }
    }

    pub fn drive_letters() -> u32 {
        unsafe { GetLogicalDrives() }
    }

    fn drive_letter(path: &Path) -> Option<char> {
        let text = path.to_string_lossy();
        let bytes = text.as_bytes();
        (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
            .then(|| (bytes[0] as char).to_ascii_uppercase())
    }

    pub fn letter_bit(path: &Path) -> Option<u32> {
        drive_letter(path).map(|c| 1u32 << (c as u8 - b'A'))
    }

    pub fn drive_kind(path: &Path) -> DriveKind {
        const DRIVE_REMOVABLE: u32 = 2;
        const DRIVE_FIXED: u32 = 3;
        const DRIVE_REMOTE: u32 = 4;
        let Some(letter) = drive_letter(path) else {
            return DriveKind::Other;
        };
        if drive_letters() & (1 << (letter as u8 - b'A')) == 0 {
            return DriveKind::Missing;
        }
        let root = wide(Path::new(&format!("{letter}:\\")));
        match unsafe { GetDriveTypeW(root.as_ptr()) } {
            DRIVE_FIXED if external_bus(letter) => DriveKind::Removable,
            DRIVE_FIXED => DriveKind::Fixed,
            DRIVE_REMOVABLE => DriveKind::Removable,
            DRIVE_REMOTE => DriveKind::Network,
            0 | 1 => DriveKind::Missing,
            _ => DriveKind::Other,
        }
    }

    // IOCTL_STORAGE_QUERY_PROPERTY with StorageDeviceProperty / PropertyStandardQuery (both 0);
    // the answer starts with STORAGE_DEVICE_DESCRIPTOR, whose RemovableMedia byte is at offset 10
    // and BusType (STORAGE_BUS_TYPE) at offset 28. Asking the volume for this does not read the disk.
    fn external_bus(letter: char) -> bool {
        const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
        const BUS_1394: u32 = 4;
        const BUS_USB: u32 = 7;
        const BUS_SD: u32 = 12;
        const BUS_MMC: u32 = 13;
        let name = wide(Path::new(&format!(r"\\.\{letter}:")));
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        let volume = Handle(handle);
        let query = [0u8; 12];
        let mut out = [0u8; 512];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                volume.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                query.as_ptr().cast(),
                query.len() as u32,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || returned < 32 {
            return false;
        }
        let bus = u32::from_le_bytes([out[28], out[29], out[30], out[31]]);
        out[10] != 0 || matches!(bus, BUS_1394 | BUS_USB | BUS_SD | BUS_MMC)
    }

    /// `Some(true)` when another program has the file open for writing (or locked), `Some(false)`
    /// when it could be opened for reading with writers shut out, `None` when it can't be opened.
    pub fn open_for_writing(path: &Path) -> Option<bool> {
        let name = wide(path);
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return (unsafe { GetLastError() } == ERROR_SHARING_VIOLATION).then_some(true);
        }
        drop(Handle(handle));
        Some(false)
    }

    pub use monitor::DriveMonitor;

    mod monitor {
        use std::sync::mpsc;
        use std::thread::JoinHandle;
        use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassW, SetWindowLongPtrW,
            GWLP_USERDATA, MSG, WM_CLOSE, WM_DESTROY, WM_DEVICECHANGE, WM_POWERBROADCAST,
            WNDCLASSW, WS_OVERLAPPED,
        };

        type Callback = Box<dyn Fn() + Send>;

        struct Window(HWND);
        // SAFETY: only used to post WM_CLOSE, which any thread may do.
        unsafe impl Send for Window {}

        /// A hidden top-level window (message-only windows don't get drive broadcasts) that calls
        /// back on WM_DEVICECHANGE and WM_POWERBROADCAST.
        pub struct DriveMonitor {
            window: Window,
            thread: Option<JoinHandle<()>>,
        }

        unsafe extern "system" fn window_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            match msg {
                WM_DEVICECHANGE | WM_POWERBROADCAST => {
                    let callback = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Callback;
                    if !callback.is_null() {
                        (*callback)();
                    }
                    1
                }
                WM_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }

        fn class_name() -> Vec<u16> {
            "GameLobbiesDriveWatch\0".encode_utf16().collect()
        }

        impl DriveMonitor {
            pub fn start(callback: impl Fn() + Send + 'static) -> std::io::Result<Self> {
                let (tx, rx) = mpsc::channel::<std::io::Result<Window>>();
                let callback: Callback = Box::new(callback);
                let thread = std::thread::Builder::new()
                    .name("drive-watch".into())
                    .spawn(move || unsafe {
                        let class = class_name();
                        let instance = GetModuleHandleW(std::ptr::null());
                        let wc = WNDCLASSW {
                            style: 0,
                            lpfnWndProc: Some(window_proc),
                            cbClsExtra: 0,
                            cbWndExtra: 0,
                            hInstance: instance,
                            hIcon: std::ptr::null_mut(),
                            hCursor: std::ptr::null_mut(),
                            hbrBackground: std::ptr::null_mut(),
                            lpszMenuName: std::ptr::null(),
                            lpszClassName: class.as_ptr(),
                        };
                        RegisterClassW(&wc);
                        let hwnd = CreateWindowExW(
                            0,
                            class.as_ptr(),
                            class.as_ptr(),
                            WS_OVERLAPPED,
                            0,
                            0,
                            0,
                            0,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            instance,
                            std::ptr::null(),
                        );
                        if hwnd.is_null() {
                            let _ = tx.send(Err(std::io::Error::last_os_error()));
                            return;
                        }
                        let raw = Box::into_raw(Box::new(callback));
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
                        let _ = tx.send(Ok(Window(hwnd)));
                        let mut msg: MSG = std::mem::zeroed();
                        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                            DispatchMessageW(&msg);
                        }
                        drop(Box::from_raw(raw));
                    })?;
                match rx.recv() {
                    Ok(Ok(window)) => Ok(Self {
                        window,
                        thread: Some(thread),
                    }),
                    Ok(Err(e)) => {
                        let _ = thread.join();
                        Err(e)
                    }
                    Err(_) => Err(std::io::Error::other("The drive watch did not start.")),
                }
            }

            #[cfg(test)]
            pub fn poke(&self) {
                unsafe {
                    // DBT_DEVNODES_CHANGED: Windows refuses to post the kinds that carry a pointer.
                    PostMessageW(self.window.0, WM_DEVICECHANGE, 0x0007, 0);
                }
            }
        }

        impl Drop for DriveMonitor {
            fn drop(&mut self) {
                unsafe {
                    PostMessageW(self.window.0, WM_CLOSE, 0, 0);
                }
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            }
        }
    }
}

#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod other {
    use super::*;

    pub struct DirWatch;

    impl DirWatch {
        pub fn start(
            _dir: &Path,
            _buffer_bytes: usize,
            _sink: impl FnMut(Batch) + Send + 'static,
        ) -> std::io::Result<Self> {
            Err(std::io::Error::other("Folder watching needs Windows."))
        }
    }

    pub struct DriveMonitor;

    impl DriveMonitor {
        pub fn start(_callback: impl Fn() + Send + 'static) -> std::io::Result<Self> {
            Err(std::io::Error::other("Drive watching needs Windows."))
        }
    }

    pub fn drive_letters() -> u32 {
        0
    }

    pub fn letter_bit(_path: &Path) -> Option<u32> {
        None
    }

    pub fn drive_kind(_path: &Path) -> DriveKind {
        DriveKind::Other
    }

    pub fn open_for_writing(_path: &Path) -> Option<bool> {
        None
    }
}

#[cfg(not(windows))]
pub use other::*;
