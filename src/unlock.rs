use crate::logw;
use crate::mangled::_7_android_8_hardware_10_biometrics_4_face_14_EnrollmentType as EnrollmentType;
use crate::mangled::_7_android_8_hardware_10_biometrics_4_face_7_Feature as Feature;
use crate::mangled::_7_android_8_hardware_9_keymaster_17_HardwareAuthToken as HardwareAuthToken;
use crate::mangled::_7_android_8_hardware_9_keymaster_9_Timestamp as Timestamp;
use crate::mangled::_7_android_8_hardware_9_keymaster_25_HardwareAuthenticatorType as HardwareAuthenticatorType;
use crate::ta;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering};

unsafe extern "C" {
    fn __system_property_set(key: *const c_char, value: *const c_char) -> c_int;
}

const CMD_REMOVE_ENROLLMENTS: u32 = 0x5201;
const CMD_GET_AUTHENTICATOR_ID: u32 = 0x5202;
const CMD_INVALIDATE_AUTHENTICATOR_ID: u32 = 0x5203;
const CMD_GET_FEATURES: u32 = 0x5204;
const CMD_SET_FEATURE: u32 = 0x5205;
const CMD_ENUMERATE_ENROLLMENTS: u32 = 0x5206;
const CMD_SET_ACTIVE_USER: u32 = 0x5207;
const CMD_GENERATE_CHALLENGE: u32 = 0x5208;
const CMD_REVOKE_CHALLENGE: u32 = 0x5209;
const CMD_ENROLL_START: u32 = 0x520a;
const CMD_ENROLL_END: u32 = 0x520b;
const CMD_AUTHENTICATE_START: u32 = 0x520c;
const CMD_AUTHENTICATE_END: u32 = 0x520d;
const CMD_RESET_LOCKOUT: u32 = 0x520e;
const CMD_PROCESS_FRAME: u32 = 0x520f;
const SECURE_FRAME_SIZE: u32 = 0x75800;
pub const ENROLL_START_OK: u32 = 0x778899;
pub const AUTHENTICATE_CONTINUE: u32 = 0x112233;
pub const AUTHENTICATE_RETRY: u32 = 0x223344;
pub const AUTHENTICATE_SUCCESS: u32 = 0x334455;
pub const AUTHENTICATE_END_OK: u32 = 0x112233;
pub const AUTHENTICATE_END_FAIL: u32 = 0x876543;
pub const FRAME_PROCESSING: u32 = 0x112233;
pub const FRAME_FINISHED: u32 = 0x445566;
const FAILED: u32 = 0xffffffff;
const MAX_ENROLLMENTS: usize = 64;
static SECURE_CAMERA: AtomicBool = AtomicBool::new(false);

fn i32_at(data: &[u8], offset: usize) -> Option<i32> {
    data.get(offset..offset + 4)?
        .try_into()
        .ok()
        .map(i32::from_le_bytes)
}

fn i64_at(data: &[u8], offset: usize) -> Option<i64> {
    data.get(offset..offset + 8)?
        .try_into()
        .ok()
        .map(i64::from_le_bytes)
}

fn success(response: &[u8]) -> bool {
    i32_at(response, 0) == Some(0)
}

fn feature_to_int(feature: Feature) -> i32 {
    match feature.0 {
        0 => 0,
        1 => 1,
        _ => 2,
    }
}

fn feature_from_int(value: i32) -> Feature {
    match value {
        0 => Feature::REQUIRE_ATTENTION,
        1 => Feature::REQUIRE_DIVERSE_POSES,
        _ => Feature::DEBUG,
    }
}

fn auth_token_bytes(token: &HardwareAuthToken) -> Option<[u8; 0x45]> {
    if token.mac.len() != 32 {
        return None;
    }
    let mut out = [0u8; 0x45];
    out[1..9].copy_from_slice(&token.challenge.to_le_bytes());
    out[9..17].copy_from_slice(&token.userId.to_le_bytes());
    out[17..25].copy_from_slice(&token.authenticatorId.to_le_bytes());
    out[25..29].copy_from_slice(&(token.authenticatorType.0 as i32).to_le_bytes());
    out[29..37].copy_from_slice(&token.timestamp.milliSeconds.to_le_bytes());
    out[37..69].copy_from_slice(&token.mac);
    Some(out)
}

pub fn init() -> bool {
    ta::init()
}

pub fn ready() -> bool {
    ta::ready()
}

pub fn set_active_user(sensor_id: i32, user_id: i32) -> bool {
    let Some(response) = ta::command(CMD_SET_ACTIVE_USER, |request| {
        request[8..12].copy_from_slice(&sensor_id.to_le_bytes());
        request[12..16].copy_from_slice(&user_id.to_le_bytes());
    }) else {
        return false;
    };
    if !success(&response) {
        return false;
    }
    let secure = i32_at(&response, 8).unwrap_or(0) != 0;
    SECURE_CAMERA.store(secure, Ordering::Relaxed);
    true
}

pub fn update_secure_camera_property() {
    let value = if SECURE_CAMERA.load(Ordering::Relaxed) {
        c"true"
    } else {
        c"false"
    };
    unsafe {
        __system_property_set(c"persist.vendor.security.securecamera".as_ptr(), value.as_ptr());
    }
}

pub fn is_secure_camera() -> bool {
    SECURE_CAMERA.load(Ordering::Relaxed)
}

pub fn generate_challenge() -> Option<i64> {
    let response = ta::command(CMD_GENERATE_CHALLENGE, |_| {})?;
    if !success(&response) {
        return None;
    }
    i64_at(&response, 8)
}

pub fn revoke_challenge(challenge: i64) -> i64 {
    let Some(response) = ta::command(CMD_REVOKE_CHALLENGE, |request| {
        request[8..16].copy_from_slice(&challenge.to_le_bytes());
    }) else {
        return 0;
    };
    if success(&response) {
        challenge
    } else {
        0
    }
}

pub fn enrolled_faces() -> i32 {
    let Some(response) = ta::command(CMD_ENUMERATE_ENROLLMENTS, |_| {}) else {
        return 0;
    };
    if !success(&response) {
        return 0;
    }
    i32_at(&response, 4).unwrap_or(0)
}

pub fn enumerate_enrollments() -> Vec<i32> {
    let Some(response) = ta::command(CMD_ENUMERATE_ENROLLMENTS, |_| {}) else {
        return Vec::new();
    };
    if !success(&response) {
        return Vec::new();
    }
    let count = i32_at(&response, 4).unwrap_or(0).clamp(0, MAX_ENROLLMENTS as i32) as usize;
    (0..count)
        .filter_map(|index| i32_at(&response, 8 + index * 4))
        .collect()
}

pub fn remove_enrollments(ids: &[i32]) -> bool {
    if ids.is_empty() {
        return true;
    }
    if ids.len() > (0x418 - 8) / 4 {
        return false;
    }
    let Some(response) = ta::command(CMD_REMOVE_ENROLLMENTS, |request| {
        request[4..8].copy_from_slice(&(ids.len() as u32).to_le_bytes());
        for (index, id) in ids.iter().enumerate() {
            let offset = 8 + index * 4;
            request[offset..offset + 4].copy_from_slice(&id.to_le_bytes());
        }
    }) else {
        return false;
    };
    success(&response)
}

pub fn get_features() -> Vec<Feature> {
    let Some(response) = ta::command(CMD_GET_FEATURES, |_| {}) else {
        return Vec::new();
    };
    if !success(&response) {
        return Vec::new();
    }
    let available = response.len().saturating_sub(8) / 4;
    let count = i32_at(&response, 4)
        .unwrap_or(0)
        .clamp(0, available as i32) as usize;
    (0..count)
        .filter_map(|index| i32_at(&response, 8 + index * 4))
        .map(|value| feature_from_int(value.clamp(0, 2)))
        .collect()
}

pub fn set_feature(token: &HardwareAuthToken, feature: Feature, enabled: bool) -> bool {
    let Some(token) = auth_token_bytes(token) else {
        logw!("hardware auth token is not valid");
        return false;
    };
    let Some(response) = ta::command(CMD_SET_FEATURE, |request| {
        request[8..12].copy_from_slice(&feature_to_int(feature).to_le_bytes());
        request[12..16].copy_from_slice(&(enabled as u32).to_le_bytes());
        request[16..16 + token.len()].copy_from_slice(&token);
    }) else {
        return false;
    };
    success(&response)
}


fn auth_token_from_bytes(data: &[u8]) -> Option<HardwareAuthToken> {
    if data.len() < 0x45 {
        return None;
    }
    Some(HardwareAuthToken {
        challenge: i64_at(data, 1)?,
        userId: i64_at(data, 9)?,
        authenticatorId: i64_at(data, 17)?,
        authenticatorType: HardwareAuthenticatorType(i32_at(data, 25)?),
        timestamp: Timestamp {
            milliSeconds: i64_at(data, 29)?,
        },
        mac: data[37..69].to_vec(),
    })
}


pub fn process_frame_with_secure_fd(fd: i32) -> (u32, u32) {
    let info = ta::SharedInfo::secure(fd, SECURE_FRAME_SIZE);
    let Some(response) = ta::command_with_shared(CMD_PROCESS_FRAME, &info, |_| {}) else {
        return (FRAME_PROCESSING, 0xffff8000);
    };
    match i32_at(&response, 0) {
        Some(0) => (
            FRAME_FINISHED,
            i32_at(&response, 8).unwrap_or(0) as u32,
        ),
        Some(_) => (
            FRAME_PROCESSING,
            i32_at(&response, 8).unwrap_or(0) as u32,
        ),
        None => (FRAME_PROCESSING, 0xffffffff),
    }
}

pub fn process_frame_with_no_secure(buffer: &mut [u8]) -> (u32, u32) {
    let info = ta::SharedInfo::userspace(buffer.as_mut_ptr() as *mut _, buffer.len() as u32);
    let Some(response) = ta::command_with_shared(CMD_PROCESS_FRAME, &info, |_| {}) else {
        return (FRAME_PROCESSING, 0xffff8000);
    };
    match i32_at(&response, 0) {
        Some(0) => (
            FRAME_FINISHED,
            i32_at(&response, 8).unwrap_or(0) as u32,
        ),
        Some(_) => (
            FRAME_PROCESSING,
            i32_at(&response, 8).unwrap_or(0) as u32,
        ),
        None => (FRAME_PROCESSING, 0xffffffff),
    }
}

pub fn enroll_start(
    token: &HardwareAuthToken,
    enrollment_type: EnrollmentType,
    features: &[Feature],
) -> u32 {
    let Some(token) = auth_token_bytes(token) else {
        logw!("hardware auth token is not valid");
        return 2;
    };
    if features.len() > (0x418 - 16 - token.len()) / 4 {
        return FAILED;
    }
    let Some(response) = ta::command(CMD_ENROLL_START, |request| {
        request[8..12].copy_from_slice(&((enrollment_type.0 == 1) as u32).to_le_bytes());
        request[12..16].copy_from_slice(&(features.len() as u32).to_le_bytes());
        for (index, feature) in features.iter().enumerate() {
            let offset = 16 + index * 4;
            request[offset..offset + 4]
                .copy_from_slice(&feature_to_int(*feature).to_le_bytes());
        }
        let offset = 16 + features.len() * 4;
        request[offset..offset + token.len()].copy_from_slice(&token);
    }) else {
        return FAILED;
    };
    if success(&response) {
        ENROLL_START_OK
    } else {
        i32_at(&response, 0).unwrap_or(-1) as u32
    }
}

pub fn enroll_end() -> i32 {
    let Some(response) = ta::command(CMD_ENROLL_END, |_| {}) else {
        return 0x876543;
    };
    if !success(&response) {
        return 0x876543;
    }
    i32_at(&response, 8).unwrap_or(0x876543)
}

pub fn authenticate_start() -> (u32, u32) {
    let Some(response) = ta::command(CMD_AUTHENTICATE_START, |_| {}) else {
        return (FAILED, 0);
    };
    match i32_at(&response, 0) {
        Some(0) => (AUTHENTICATE_CONTINUE, 0),
        Some(3) => (
            AUTHENTICATE_SUCCESS,
            i32_at(&response, 8).unwrap_or(0) as u32,
        ),
        Some(4) => (AUTHENTICATE_RETRY, 0),
        _ => (FAILED, 0),
    }
}

pub fn authenticate_end() -> (u32, i32, Option<HardwareAuthToken>) {
    let Some(response) = ta::command(CMD_AUTHENTICATE_END, |_| {}) else {
        return (AUTHENTICATE_END_FAIL, 0, None);
    };
    if !success(&response) {
        return (AUTHENTICATE_END_FAIL, 0, None);
    }
    let enrollment_id = i32_at(&response, 8).unwrap_or(0);
    let token = response
        .get(0x13..0x13 + 0x45)
        .and_then(auth_token_from_bytes);
    (AUTHENTICATE_END_OK, enrollment_id, token)
}

pub fn authenticator_id() -> i64 {
    let Some(response) = ta::command(CMD_GET_AUTHENTICATOR_ID, |_| {}) else {
        return 0;
    };
    if !success(&response) {
        return 0;
    }
    i64_at(&response, 8).unwrap_or(0)
}

pub fn invalidate_authenticator_id() -> i64 {
    let Some(response) = ta::command(CMD_INVALIDATE_AUTHENTICATOR_ID, |_| {}) else {
        return 0;
    };
    if !success(&response) {
        return 0;
    }
    i64_at(&response, 8).unwrap_or(0)
}

pub fn reset_lockout(token: &HardwareAuthToken) -> bool {
    let Some(token) = auth_token_bytes(token) else {
        logw!("hardware auth token is not valid");
        return false;
    };
    let Some(response) = ta::command(CMD_RESET_LOCKOUT, |request| {
        request[8..8 + token.len()].copy_from_slice(&token);
    }) else {
        return false;
    };
    success(&response)
}
