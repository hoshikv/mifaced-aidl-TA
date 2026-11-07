use crate::{logi, logw};
use std::ffi::CString;
use std::fs;
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;
use std::slice;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const REQUEST_SIZE: usize = 0x800;
const RESPONSE_SIZE: usize = 0x800;
const PRIVATE_REQUEST_SIZE: usize = 0x418;
const PRIVATE_RESPONSE_SIZE: usize = 0x408;
const KEYMASTER_REQUEST_SIZE: usize = 0x400;
const KEYMASTER_RESPONSE_SIZE: usize = 0x400;
const KEYMASTER_CMD_SIZE: usize = 0x10c;
const EXTRA_SIZE: usize = 0x40;
const INIT_CMD: u32 = 0x5001;
const AUTH_TOKEN_KEY_CMD: u32 = 0x205;

type StartApp = unsafe extern "C" fn(
    *mut *mut c_void,
    *const c_char,
    *const c_char,
    u32,
) -> c_int;
type StartAppV2 = unsafe extern "C" fn(
    *mut *mut c_void,
    *const c_char,
    *const c_void,
    u32,
    u32,
) -> c_int;
type SendCmd =
    unsafe extern "C" fn(*mut c_void, *mut c_void, u32, *mut c_void, u32) -> c_int;
type SendModifiedCmd = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    u32,
    *mut c_void,
    u32,
    *mut IonFdInfo,
) -> c_int;
type SetBandwidth = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type ShutdownApp = unsafe extern "C" fn(*mut *mut c_void) -> c_int;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct IonFdInfo {
    fd: i32,
    offset: u32,
}

struct Api {
    _lib: *mut c_void,
    start: StartApp,
    start_v2: Option<StartAppV2>,
    send: SendCmd,
    send_modified: Option<SendModifiedCmd>,
    set_bandwidth: Option<SetBandwidth>,
    shutdown: ShutdownApp,
}

unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<Option<Api>> = OnceLock::new();
static TA: Mutex<Option<Ta>> = Mutex::new(None);

fn align(value: usize) -> usize {
    (value + EXTRA_SIZE - 1) & !(EXTRA_SIZE - 1)
}

fn load_api() -> Option<Api> {
    let mut lib = ptr::null_mut();
    for name in [
        "libQSEEComAPI.so",
        "/vendor/lib64/libQSEEComAPI.so",
        "/odm/lib64/libQSEEComAPI.so",
        "/system/lib64/libQSEEComAPI.so",
    ] {
        let Ok(name) = CString::new(name) else {
            continue;
        };
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW) };
        if !handle.is_null() {
            lib = handle;
            break;
        }
    }
    if lib.is_null() {
        logw!("load libQSEEComAPI failed");
        return None;
    }
    unsafe {
        let start = libc::dlsym(lib, c"QSEECom_start_app".as_ptr());
        let send = libc::dlsym(lib, c"QSEECom_send_cmd".as_ptr());
        let shutdown = libc::dlsym(lib, c"QSEECom_shutdown_app".as_ptr());
        if start.is_null() || send.is_null() || shutdown.is_null() {
            libc::dlclose(lib);
            return None;
        }
        let start_v2 = libc::dlsym(lib, c"QSEECom_start_app_V2".as_ptr());
        let send_modified = libc::dlsym(lib, c"QSEECom_send_modified_cmd_64".as_ptr());
        let set_bandwidth = libc::dlsym(lib, c"QSEECom_set_bandwidth".as_ptr());
        Some(Api {
            _lib: lib,
            start: std::mem::transmute(start),
            start_v2: if start_v2.is_null() {
                None
            } else {
                Some(std::mem::transmute(start_v2))
            },
            send: std::mem::transmute(send),
            send_modified: if send_modified.is_null() {
                None
            } else {
                Some(std::mem::transmute(send_modified))
            },
            set_bandwidth: if set_bandwidth.is_null() {
                None
            } else {
                Some(std::mem::transmute(set_bandwidth))
            },
            shutdown: std::mem::transmute(shutdown),
        })
    }
}

fn api() -> Option<&'static Api> {
    API.get_or_init(load_api).as_ref()
}

#[derive(Clone, Copy)]
pub struct SharedInfo {
    pub buffer: *mut c_void,
    pub fd: i32,
    pub size: u32,
    pub flag: u8,
    pub fd2: i32,
    pub size2: u32,
    pub flag2: u8,
}

impl SharedInfo {
    pub fn secure(fd: i32, size: u32) -> Self {
        Self {
            buffer: ptr::null_mut(),
            fd,
            size,
            flag: 1,
            fd2: -1,
            size2: 0,
            flag2: 0,
        }
    }

    pub fn userspace(buffer: *mut c_void, size: u32) -> Self {
        Self {
            buffer,
            fd: -1,
            size,
            flag: 1,
            fd2: -1,
            size2: 0,
            flag2: 0,
        }
    }
}

struct Ta {
    api: &'static Api,
    handle: *mut c_void,
    response_offset: usize,
    private: bool,
}

unsafe impl Send for Ta {}

impl Drop for Ta {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                (self.api.shutdown)(&mut self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

impl Ta {
    fn load(name: &str, request_size: usize, response_size: usize, private: bool) -> Option<Self> {
        let api = api()?;
        let sb_size = align(request_size) + align(response_size) + align(EXTRA_SIZE) + align(4);
        let cname = CString::new(name).ok()?;
        for path in [
            "/vendor/firmware_mnt/image",
            "/firmware/image",
            "/system/etc/firmware",
        ] {
            let Ok(cpath) = CString::new(path) else {
                continue;
            };
            let mut handle = ptr::null_mut();
            let ret = unsafe {
                (api.start)(
                    &mut handle,
                    cpath.as_ptr(),
                    cname.as_ptr(),
                    sb_size as u32,
                )
            };
            if ret == 0 && !handle.is_null() {
                return Some(Self {
                    api,
                    handle,
                    response_offset: align(request_size) + align(EXTRA_SIZE),
                    private,
                });
            }
        }
        if let Some(start_v2) = api.start_v2 {
            for path in [
                "/vendor/firmware_mnt/image",
                "/firmware/image",
                "/system/etc/firmware",
            ] {
                let Ok(image) = fs::read(format!("{path}/{name}.mbn")) else {
                    continue;
                };
                let mut handle = ptr::null_mut();
                let ret = unsafe {
                    start_v2(
                        &mut handle,
                        cname.as_ptr(),
                        image.as_ptr() as *const c_void,
                        image.len() as u32,
                        sb_size as u32,
                    )
                };
                if ret == 0 && !handle.is_null() {
                    return Some(Self {
                        api,
                        handle,
                        response_offset: align(request_size) + align(EXTRA_SIZE),
                        private,
                    });
                }
            }
        }
        None
    }

    fn send(&self, request: &[u8], response_size: usize) -> Option<Vec<u8>> {
        self.send_with_shared(request, response_size, None)
    }

    fn send_with_shared(
        &self,
        request: &[u8],
        response_size: usize,
        shared: Option<&SharedInfo>,
    ) -> Option<Vec<u8>> {
        let base = unsafe { *(self.handle as *mut *mut u8) };
        if base.is_null() {
            return None;
        }
        logw!(
            "TA send cmd={:02x?} req32={:02x?}",
            &request[..4],
            &request[..request.len().min(32)]
        );
        let extra = if self.private { EXTRA_SIZE } else { 0 };
        let aligned_request = align(request.len());
        let send_size = aligned_request + extra;
        let receive_size = align(response_size) + extra;
        unsafe {
            ptr::copy_nonoverlapping(request.as_ptr(), base, request.len());
            ptr::write_bytes(base.add(request.len()), 0, send_size - request.len());
            let response = base.add(self.response_offset);
            ptr::write_bytes(response, 0, receive_size);
            let ret = if let Some(info) = shared {
                let send_modified = self.api.send_modified?;
                let private = base.add(aligned_request);
                ptr::write_unaligned(private.add(4) as *mut u32, request.len() as u32);
                ptr::write_unaligned(private.add(8) as *mut u32, response_size as u32);
                ptr::write_unaligned(private.add(0x18) as *mut i32, info.fd);
                ptr::write_unaligned(private.add(0x1c) as *mut u32, info.size);
                *private.add(0x20) = info.flag;
                ptr::write_unaligned(private.add(0x30) as *mut i32, info.fd2);
                ptr::write_unaligned(private.add(0x34) as *mut u32, info.size2);
                *private.add(0x38) = info.flag2;
                let mut ion = [IonFdInfo::default(); 4];
                ion[0].fd = info.fd;
                ion[0].offset = (aligned_request + 0x10) as u32;
                if info.fd2 >= 0 || info.flag2 != 0 {
                    ion[1].fd = info.fd2;
                    ion[1].offset = (aligned_request + 0x28) as u32;
                }
                if let Some(set_bandwidth) = self.api.set_bandwidth {
                    set_bandwidth(self.handle, 1);
                }
                let ret = send_modified(
                    self.handle,
                    base as *mut c_void,
                    send_size as u32,
                    response as *mut c_void,
                    receive_size as u32,
                    ion.as_mut_ptr(),
                );
                if let Some(set_bandwidth) = self.api.set_bandwidth {
                    set_bandwidth(self.handle, 0);
                }
                ret
            } else {
                if self.private {
                    let private = base.add(aligned_request);
                    ptr::write_unaligned(private.add(4) as *mut u32, request.len() as u32);
                    ptr::write_unaligned(private.add(8) as *mut u32, response_size as u32);
                }
                (self.api.send)(
                    self.handle,
                    base as *mut c_void,
                    send_size as u32,
                    response as *mut c_void,
                    receive_size as u32,
                )
            };
            if ret != 0 {
                return None;
            }
            logw!(
                "TA recv ret={} rsp32={:02x?}",
                ret,
                slice::from_raw_parts(response, response_size.min(32))
            );
            Some(slice::from_raw_parts(response, response_size).to_vec())
        }
    }

    fn command(&self, command: u32, fill: impl FnOnce(&mut [u8; PRIVATE_REQUEST_SIZE])) -> Option<Vec<u8>> {
        let mut request = [0u8; PRIVATE_REQUEST_SIZE];
        request[0..4].copy_from_slice(&command.to_le_bytes());
        fill(&mut request);
        self.send(&request, PRIVATE_RESPONSE_SIZE)
    }

    fn command_with_shared(
        &self,
        command: u32,
        info: &SharedInfo,
        fill: impl FnOnce(&mut [u8; PRIVATE_REQUEST_SIZE]),
    ) -> Option<Vec<u8>> {
        let mut request = [0u8; PRIVATE_REQUEST_SIZE];
        request[0..4].copy_from_slice(&command.to_le_bytes());
        fill(&mut request);
        self.send_with_shared(&request, PRIVATE_RESPONSE_SIZE, Some(info))
    }
}

fn auth_token_key() -> Option<Vec<u8>> {
    let ta = Ta::load(
        "keymaster64",
        KEYMASTER_REQUEST_SIZE,
        KEYMASTER_RESPONSE_SIZE,
        false,
    )?;
    let mut request = [0u8; 8];
    request[0..4].copy_from_slice(&AUTH_TOKEN_KEY_CMD.to_le_bytes());
    request[4..8].copy_from_slice(&0x10u32.to_le_bytes());
    let response = ta.send(&request, KEYMASTER_CMD_SIZE)?;
    if response.len() < 12 {
        return None;
    }
    let status = i32::from_le_bytes(response[0..4].try_into().ok()?);
    let offset = u32::from_le_bytes(response[4..8].try_into().ok()?) as usize;
    let length = u32::from_le_bytes(response[8..12].try_into().ok()?) as usize;
    logw!(
        "auth key status={status} offset={offset} len={length} head={:02x?}",
        &response[..response.len().min(32)]
    );
    if status != 0 {
        return None;
    }
    if length == 0 || offset.checked_add(length)? > response.len() {
        return None;
    }
    Some(response[offset..offset + length].to_vec())
}

fn init_locked(slot: &mut Option<Ta>) -> bool {
    if slot.is_some() {
        return true;
    }
    let Some(ta) = Ta::load("seccammi", REQUEST_SIZE, RESPONSE_SIZE, true) else {
        logw!("load seccammi TA failed");
        return false;
    };
    logi!("seccammi TA loaded");
    thread::sleep(Duration::from_secs(5));
    let Some(key) = auth_token_key() else {
        logw!("get auth token key failed");
        return false;
    };
    if key.len() > PRIVATE_REQUEST_SIZE - 8 {
        logw!("auth token key is too long");
        return false;
    }
    let mut request = [0u8; PRIVATE_REQUEST_SIZE];
    request[0..4].copy_from_slice(&INIT_CMD.to_le_bytes());
    request[4..8].copy_from_slice(&(key.len() as u32).to_le_bytes());
    request[8..8 + key.len()].copy_from_slice(&key);
    let Some(response) = ta.send(&request, PRIVATE_RESPONSE_SIZE) else {
        logw!("send TA init command failed");
        return false;
    };
    if response.len() < 4 || i32::from_le_bytes(response[0..4].try_into().unwrap()) != 0 {
        logw!("TA init returned an error");
        return false;
    }
    *slot = Some(ta);
    logi!("TA init success");
    true
}

pub fn init() -> bool {
    let mut slot = TA.lock().unwrap_or_else(|e| e.into_inner());
    init_locked(&mut slot)
}

pub fn ready() -> bool {
    TA.lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

pub fn command(command: u32, fill: impl FnOnce(&mut [u8; PRIVATE_REQUEST_SIZE])) -> Option<Vec<u8>> {
    let mut slot = TA.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() && !init_locked(&mut slot) {
        return None;
    }
    slot.as_ref()?.command(command, fill)
}

pub fn command_with_shared(
    command: u32,
    info: &SharedInfo,
    fill: impl FnOnce(&mut [u8; PRIVATE_REQUEST_SIZE]),
) -> Option<Vec<u8>> {
    let mut slot = TA.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() && !init_locked(&mut slot) {
        return None;
    }
    slot.as_ref()?.command_with_shared(command, info, fill)
}
