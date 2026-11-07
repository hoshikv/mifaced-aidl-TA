# mifaced-rs

A from-scratch Rust implementation of the Android Face HAL (AIDL V3) and the
Xiaomi `IMiSecCam` HAL for the Xiaomi `peridot` platform.

The executable replaces the stock `/odm/bin/hw/mifaced` and provides two Binder
services:

- `android.hardware.biometrics.face.IFace/default`
- `vendor.xiaomi.hardware.seccam.IMiSecCam/default`

It drives the front camera through the Camera2 NDK, processes frames through
the vendor `seccammi` trusted application (TA) over Qualcomm QSEECom, and
returns Keymaster `HardwareAuthToken` values to the Android biometric stack.

The implementation is a single Rust binary. No C++, JNI, HIDL, Soong module, or
AIDL compiler is required at build time; the generated AIDL bindings are checked
into `src/`.

## Scope and status

| Area | Status |
| --- | --- |
| `IFace` / `ISession` V3 | Implemented |
| Enrollment + preview | Implemented |
| Authentication + HAT | Implemented |
| Enrollment enumeration/removal | Implemented |
| Features / authenticator ID / lockout | Implemented |
| Camera2 secure/non-secure frames | Implemented |
| QSEECom TA transport | Implemented |
| `IMiSecCam` | Compatibility stub |
| Proprietary TA / firmware | Not included |

This repository contains only the non-secure-side HAL. The `seccammi` TA,
`keymaster64` TA, camera provider, firmware images, and signing keys are
proprietary components already present on the target device. The HAL must run
on a system whose firmware exposes the matching TA command ABI.

## Architecture

```text
┌─────────────────────────────────────────────────────────────────────┐
│ Android framework                                                   │
│  FaceService / Settings / Keyguard                                  │
│    │ Binder: IFace, ISession, ISessionCallback                      │
│    │ Binder: IMiSecCam (compatibility)                              │
└────┼────────────────────────────────────────────────────────────────┘
     │
┌────▼────────────────────────────────────────────────────────────────┐
│ /odm/bin/hw/mifaced (this project)                                  │
│                                                                     │
│  main.rs ── registers Binder services, joins thread pool            │
│  service.rs ─ IFace / ISession state machine, callbacks, workers    │
│  unlock.rs ─ typed TA command layer, HAT serialization              │
│  ta.rs ───── QSEECom FFI, shared buffers, secure/ION descriptors    │
│  camera.rs ─ Camera2 NDK FFI, image reader, preview surface         │
│  seccam.rs ─ IMiSecCam Binder endpoint                              │
└────┬──────────────────────────────┬─────────────────────────────────┘
     │ dlopen/dlsym                  │ dlopen/dlsym
     │                              │
┌────▼──────────────────┐   ┌───────▼─────────────────────────────────┐
│ libcamera2ndk_vendor  │   │ libQSEEComAPI                           │
│ libmediandk           │   │                                         │
│ libnativewindow       │   │  start_app / start_app_V2              │
│                       │   │  send_cmd / send_modified_cmd_64       │
│ Camera provider,      │   │  set_bandwidth / shutdown_app          │
│ secure buffers        │   └───────┬─────────────────────────────────┘
└───────────────────────┘           │
                                    │ QSEECom
                              ┌─────▼──────────────────────────────┐
                              │ Qualcomm TEE / QSEE                │
                              │  seccammi TA                       │
                              │  keymaster64 TA                    │
                              │                                    │
                              │  templates, matching, HAT MAC      │
                              └────────────────────────────────────┘
```

The non-secure world never stores face templates. It forwards frame buffers or
secure-buffer file descriptors to the TA and forwards the resulting
`HardwareAuthToken` back to the framework.

## Runtime model

`src/main.rs`:

1. Starts logcat output under the `mifaced` tag.
2. Optionally opens the camera once when `/data/local/tmp/camtest` exists.
3. Sets the Binder thread-pool limit to `0` (platform default).
4. Calls `Face::init()`, which initializes the TA connection.
5. Registers `IFace/default` and `IMiSecCam/default`.
6. Joins the Binder thread pool.

The TA is initialized during `Face::init()`. If initialization fails, the
service is still registered; the command layer retries initialization on the
next TA command. Startup initialization performs the firmware load, the
Keymaster auth-token-key exchange, and the `seccammi` init handshake.

Each `createSession` creates one `Session` object with its own state
(`Idle`, `Busy`, `Closed`) and callback. Long-running enrollment and
authentication operations run on named worker threads (`face-enroll`,
`face-authenticate`). A cancellation signal sets an atomic flag and wakes the
frame wait condition.

Global resources are serialized:

- The TA is protected by a process-wide `Mutex`.
- The camera is protected by a process-wide busy flag; only one camera session
  can be open at a time.

## Repository layout

Every tracked path is listed below. The local `.cargo/config.toml` is ignored
and is created from `.cargo/config.toml.example`.

```text
.
├── .cargo
│   └── config.toml.example
├── aidl
│   └── vendor
│       └── xiaomi
│           └── hardware
│               └── seccam
│                   ├── IMiSecCam.aidl
│                   └── IMiSecCamCallback.aidl
├── src
│   ├── bin
│   │   ├── ext_cmd.rs
│   │   └── test_client.rs
│   ├── gen
│   │   ├── android
│   │   │   └── hardware
│   │   │       ├── biometrics
│   │   │       │   ├── common
│   │   │       │   │   ├── AuthenticateReason.rs
│   │   │       │   │   ├── CommonProps.rs
│   │   │       │   │   ├── ComponentInfo.rs
│   │   │       │   │   ├── DisplayState.rs
│   │   │       │   │   ├── ICancellationSignal.rs
│   │   │       │   │   ├── OperationContext.rs
│   │   │       │   │   ├── OperationReason.rs
│   │   │       │   │   ├── SensorStrength.rs
│   │   │       │   │   └── WakeReason.rs
│   │   │       │   └── face
│   │   │       │       ├── AcquiredInfo.rs
│   │   │       │       ├── AuthenticationFrame.rs
│   │   │       │       ├── BaseFrame.rs
│   │   │       │       ├── Cell.rs
│   │   │       │       ├── EnrollmentFrame.rs
│   │   │       │       ├── EnrollmentStage.rs
│   │   │       │       ├── EnrollmentStageConfig.rs
│   │   │       │       ├── EnrollmentType.rs
│   │   │       │       ├── Error.rs
│   │   │       │       ├── FaceSensorType.rs
│   │   │       │       ├── Feature.rs
│   │   │       │       ├── IFace.rs
│   │   │       │       ├── ISession.rs
│   │   │       │       ├── ISessionCallback.rs
│   │   │       │       └── SensorProps.rs
│   │   │       ├── common
│   │   │       │   ├── Ashmem.rs
│   │   │       │   ├── MappableFile.rs
│   │   │       │   └── NativeHandle.rs
│   │   │       └── keymaster
│   │   │           ├── HardwareAuthToken.rs
│   │   │           ├── HardwareAuthenticatorType.rs
│   │   │           ├── SecurityLevel.rs
│   │   │           ├── Timestamp.rs
│   │   │           └── VerificationToken.rs
│   │   └── vendor
│   │       └── xiaomi
│   │           └── hardware
│   │               └── seccam
│   │                   ├── IMiSecCam.rs
│   │                   └── IMiSecCamCallback.rs
│   ├── camera.rs
│   ├── lib.rs
│   ├── log.rs
│   ├── main.rs
│   ├── seccam.rs
│   ├── service.rs
│   ├── ta.rs
│   └── unlock.rs
├── vendor
│   └── binder_ndk_sys
│       ├── src
│       │   ├── include_cpp
│       │   │   └── android
│       │   │       ├── binder_auto_utils.h
│       │   │       ├── binder_enums.h
│       │   │       ├── binder_interface_utils.h
│       │   │       ├── binder_internal_logging.h
│       │   │       ├── binder_parcel_utils.h
│       │   │       ├── binder_parcelable_utils.h
│       │   │       └── binder_to_string.h
│       │   ├── include_ndk
│       │   │   └── android
│       │   │       ├── binder_ibinder.h
│       │   │       ├── binder_ibinder_jni.h
│       │   │       ├── binder_parcel.h
│       │   │       ├── binder_parcel_jni.h
│       │   │       └── binder_status.h
│       │   ├── include_platform
│       │   │   └── android
│       │   │       ├── binder_ibinder_platform.h
│       │   │       ├── binder_libbinder.h
│       │   │       ├── binder_manager.h
│       │   │       ├── binder_parcel_platform.h
│       │   │       ├── binder_process.h
│       │   │       ├── binder_shell.h
│       │   │       └── binder_stability.h
│       │   ├── BinderBindings.hpp
│       │   ├── lib.rs
│       │   └── symbols.txt
│       ├── Cargo.toml
│       ├── Cargo.toml.orig
│       └── build.rs
├── .gitignore
├── Cargo.lock
├── Cargo.toml
└── README.md
```

Path responsibilities:

| Path | Purpose |
| --- | --- |
| `aidl/vendor/xiaomi/hardware/seccam/IMiSecCam.aidl` | Xiaomi secure-camera Binder interface |
| `aidl/vendor/xiaomi/hardware/seccam/IMiSecCamCallback.aidl` | Secure-camera frame callback |
| `src/main.rs` | Process entry point, Binder service registration |
| `src/lib.rs` | Module graph and AIDL-generated module re-exports |
| `src/service.rs` | `IFace` / `ISession`, session state, workers, callbacks, lockout |
| `src/camera.rs` | Camera2 NDK FFI, image reader, preview `NativeHandle` bridge |
| `src/ta.rs` | QSEECom FFI, TA loading, shared-memory/ION transport |
| `src/unlock.rs` | Typed `seccammi` command wrapper, status codes, HAT layout |
| `src/seccam.rs` | `IMiSecCam` compatibility service |
| `src/log.rs` | `logd!`/`logi!`/`logw!`/`loge!` macros over `__android_log_print` |
| `src/bin/ext_cmd.rs` | TA initialization, challenge, feature, and identity probe |
| `src/bin/test_client.rs` | AIDL `IFace`/`ISession` smoke client |
| `src/gen/android/` | Checked-in AIDL-generated biometric/keymaster/common types |
| `src/gen/vendor/xiaomi/hardware/seccam/` | Checked-in AIDL-generated seccam types |
| `vendor/binder_ndk_sys/` | Patched Binder NDK bindings and target stub build |
| `Cargo.toml` | Crate manifest and local `binder_ndk_sys` patch |
| `Cargo.lock` | Reproducible dependency versions |

The `target/` directory is build output and is not tracked.

## Face HAL implementation

### Sensor properties

`getSensorProps()` returns one RGB sensor:

| Property | Value |
| --- | --- |
| `sensorId` | `8` |
| `sensorStrength` | `CONVENIENCE` |
| `maxEnrollmentsPerUser` | `2` |
| `sensorType` | `RGB` |
| `halControlsPreview` | `true` |
| `previewDisplayId` | `0` |
| `enrollPreviewWidth` | `480` |
| `enrollPreviewHeight` | `640` |
| `enrollTranslationX` | `100.0` |
| `enrollTranslationY` | `50.0` |
| `enrollPreviewScale` | `1.0` |
| `supportsDetectInteraction` | `false` |

Two component-info records are advertised: `mi_front_sensor` with hardware
version `mi-front`, firmware version `1.0.0`, serial `00000001`, and
`mi_face_algo` with software version `3.0.0`. These values are static properties
of this HAL, not a live firmware query.

`createSession(sensorId, userId, callback)` calls TA command `0x5207`
(`set_active_user`). The TA response also reports whether the platform expects
secure camera buffers. The HAL stores that bit and writes
`persist.vendor.security.securecamera=true|false` so other vendor components can
see the same policy.

### Session operation map

| AIDL method | Behavior |
| --- | --- |
| `generateChallenge` | TA `0x5208`; returns challenge or `0` |
| `revokeChallenge` | TA `0x5209`; echoes revoked challenge |
| `getEnrollmentConfig` | Returns an empty list |
| `enroll` | TA `0x520a`, opens camera, process frames, TA `0x520b` |
| `authenticate` | TA `0x520c`, opens camera, process frames, TA `0x520d` |
| `detectInteraction` | Unsupported; reports `UNABLE_TO_PROCESS` |
| `enumerateEnrollments` | TA `0x5206`; callback with ID list |
| `removeEnrollments` | TA `0x5201`; callback with removed IDs |
| `getFeatures` | TA `0x5204`; requires at least one enrolled face |
| `setFeature` | TA `0x5205`; HAT required |
| `getAuthenticatorId` | TA `0x5202`; callback with ID |
| `invalidateAuthenticatorId` | TA `0x5203`; callback with new ID |
| `resetLockout` | TA `0x520e`; HAT required |
| `close` | Marks the session closed; emits `onSessionClosed` |
| `*WithContext` | Delegates to the non-context implementation |
| `onContextChanged` | No-op |

Session operations are serialized by `Session::begin()`. If the state is not
`Idle`, the HAL retries up to six times with increasing 150 ms delays. A closed
session rejects new work. All work paths restore the state to `Idle` on
completion unless the session was closed.

Vendor error codes used by this HAL:

- `0x7d1` — session state machine error
- `0x7d4` — camera open error

### Enrollment flow

1. The framework calls `enroll(hat, enrollmentType, features, previewSurface)`.
2. The HAL converts the AIDL `HardwareAuthToken` to its packed 69-byte form and
   sends `0x520a` (`enroll_start`) with the enrollment type, feature count,
   feature list, and token. Success is reported as `0x778899`.
3. The camera opens with the current secure/non-secure mode. If the framework
   supplied a preview `NativeHandle`, the HAL converts it into a
   `native_handle_t` and adds a second Camera2 output for preview in addition to
   the image-reader output.
4. Each image is processed by TA command `0x520f` (`process_frame`):
   - secure mode: the `AHardwareBuffer` native handle is inspected and its file
     descriptor is passed to the TA through QSEECom;
   - non-secure mode: YUV420_888 is converted to NV12 and sent through the
     shared-buffer path.
5. A non-zero TA process status is reported through
   `onEnrollmentFrame(EnrollmentFrame { stage: FIRST_FRAME_RECEIVED,
   data: BaseFrame { acquiredInfo: VENDOR, vendorCode: info, .. } })`.
   A zero status ends the frame loop.
6. The HAL calls `0x520b` (`enroll_end`). The returned value is used as the
   enrollment ID for `onEnrollmentProgress(enrollmentId, 0)`.
7. The camera remains open for 3800 ms after the success callback while frames
   continue to be acquired and deleted. This keeps the preview stream alive
   while the framework runs its enrollment success animation and detaches the
   preview surface, and it prevents image-reader backpressure from stalling the
   camera pipeline.
8. The camera is torn down; errors, cancellation, and timeouts are translated to
   the corresponding Face HAL error callback.

Enrollment timeout is 60 seconds. `EnrollmentFrame` values are intentionally
coarse: all in-progress frames use `FIRST_FRAME_RECEIVED` with
`AcquiredInfo::VENDOR`; progress detail is carried in `vendorCode`.

### Authentication flow

1. The framework calls `authenticate(operationId)`.
2. The HAL sends `0x520c` (`authenticate_start`). The TA response status selects
   the path:
   - `0` — continue and open the camera;
   - `3` — report `onLockoutTimed(value)` and finish;
   - `4` — report `onLockoutPermanent()` and finish;
   - anything else — report `UNABLE_TO_PROCESS`.
3. The camera is opened without a preview surface and frames are processed with
   `0x520f`, identically to enrollment.
4. On frame completion, the HAL sends `0x520d` (`authenticate_end`). A zero
   status yields the enrollment ID and a packed 69-byte HAT at response offset
   `0x13`. The HAL parses the HAT into the AIDL `HardwareAuthToken` and emits
   `onAuthenticationSucceeded(enrollmentId, hat)`.
5. Any failure, missing token, timeout, cancellation, or camera error produces
   `onAuthenticationFailed()` or the corresponding error callback.

Authentication timeout is 5 seconds. The HAL does not verify the HAT MAC; the
token is produced by the TA and consumed by the framework/Keymaster.

### Success-hold and buffer draining

The image reader is created with `maxImages = 4`. If the HAL stops calling
`AImageReader_acquireLatestImage` while the camera remains active, the producer
eventually blocks when all reader slots are full. The 3800 ms success hold
therefore includes an explicit acquire/delete loop:

```text
wait for frame or hold deadline
while acquireLatestImage() succeeds:
    delete image
```

This both preserves the preview stream for the framework’s success transition
and prevents a stalled camera pipeline.

## Camera pipeline

Camera access is runtime-bound with `dlopen`/`dlsym`; there is no link-time
dependency on the vendor camera libraries.

Libraries searched, in order:

- `libcamera2ndk_vendor.so`, `/vendor/lib64/libcamera2ndk_vendor.so`,
  `libcamera2ndk.so`, `/system/lib64/libcamera2ndk.so`
- `libmediandk.so`, `/system/lib64/libmediandk.so`
- `libnativewindow.so`, `/system/lib64/libnativewindow.so`

Camera setup:

| Setting | Value |
| --- | --- |
| Camera selection | First camera reporting `LENS_FACING_FRONT` |
| Template | `TEMPLATE_PREVIEW` |
| Image size | `640x480` |
| Image format | `YUV_420_888` (`0x23`) |
| Reader capacity | `4` |
| Non-secure usage | `USAGE_CPU_READ_OFTEN` (`3`) |
| Secure usage | `USAGE_PROTECTED` (`0x4000`) |
| Request tag | `com.xiaomi.sessionparams.faceunlockMode` |
| Tag value | `1` with preview, `2` without preview |

The HAL builds one capture session containing:

- an `AImageReader` output used for TA frame processing;
- optionally, the framework preview output converted from AIDL `NativeHandle`.

The preview conversion constructs a `native_handle_t`-compatible word array:

```text
version = 12
numFds  = number of file descriptors
numInts = number of integer words
fds[]   = duplicated file descriptors
ints[]  = original NativeHandle integer payload
```

The duplicated fds are closed when `PreviewSurface` is dropped.

Secure frame extraction:

```text
AImage_getHardwareBuffer(image)
  -> AHardwareBuffer_getNativeHandle(buffer)
  -> native_handle_t.fd[0]
  -> unlock::process_frame_with_secure_fd(fd)
```

The TA receives only the buffer fd and metadata; userspace does not map or copy
protected pixels.

Teardown order is: stop repeating request, close capture session, free camera
output targets, free preview targets, free outputs, delete image reader, free
container, free request, close camera device, delete camera manager. The busy
flag is cleared after teardown.

## TA and TEE interface

### QSEECom binding

`src/ta.rs` loads `libQSEEComAPI.so` from the default namespace or from
`/vendor/lib64`, `/odm/lib64`, `/system/lib64`, and resolves:

- `QSEECom_start_app`
- `QSEECom_start_app_V2` (optional, in-memory image load)
- `QSEECom_send_cmd`
- `QSEECom_send_modified_cmd_64` (optional)
- `QSEECom_set_bandwidth` (optional)
- `QSEECom_shutdown_app`

### Firmware load

For each of these directories:

1. `/vendor/firmware_mnt/image`
2. `/firmware/image`
3. `/system/etc/firmware`

the loader calls `QSEECom_start_app(dir, name, sb_size)`. If that fails and
`QSEECom_start_app_V2` is available, it reads `<dir>/<name>.mbn` into memory and
loads that image.

Two TAs are used:

| TA | Request/response size | Private buffer | Purpose |
| --- | --- | --- | --- |
| `seccammi` | `0x800` / `0x800` | yes | Face templates, matching, HAT generation |
| `keymaster64` | `0x400` / `0x400` | no | Auth-token key retrieval |

`seccammi` is kept open for the process lifetime. `keymaster64` is opened
temporarily during initialization.

### Shared-buffer layout

QSEECom shared memory is allocated with:

```text
sb_size = align(request_size) + align(response_size)
        + align(0x40) + align(4)
align(x) = (x + 0x3f) & ~0x3f
```

The response offset is always `align(request_size) + 0x40`. For a private TA
(`seccammi`), the gap is the private metadata block:

```text
base + 0x000                     request
base + align(request_size)       private metadata block (0x40 bytes)
base + align(request_size) + 0x40 response
```

For a non-private TA (`keymaster64`), the 0x40-byte gap remains unused, and
`send_size`/`receive_size` are the aligned request/response sizes without the
extra block.

Private metadata fields used by `send_modified_cmd_64`:

| Offset | Field |
| --- | --- |
| `+0x04` | request length |
| `+0x08` | response length |
| `+0x18` | secure buffer fd 1 |
| `+0x1c` | buffer size 1 |
| `+0x20` | buffer flag 1 |
| `+0x30` | secure buffer fd 2 |
| `+0x34` | buffer size 2 |
| `+0x38` | buffer flag 2 |

The ION descriptor array describes the same buffers:

```text
ion[0] = { fd = fd1, offset = aligned_request + 0x10 }
ion[1] = { fd = fd2, offset = aligned_request + 0x28 }   (if used)
```

`QSEECom_set_bandwidth(handle, 1)` is called before a shared-buffer transfer
and `0` afterwards.

### Initialization handshake

1. Load `seccammi` with private buffers.
2. Wait 5 seconds for the TA/firmware initialization sequence.
3. Load `keymaster64` and request the auth-token key:
   - request: `u32 cmd = 0x205`, `u32 length = 0x10`
   - response: `status: i32`, `offset: u32`, `length: u32`, key bytes at
     `response[offset..offset+length]`
4. Send `0x5001` to `seccammi`:
   - `+0`: command `0x5001`
   - `+4`: key length
   - `+8`: opaque Keymaster auth-token key
   - response: `status: i32 == 0`
5. Cache the initialized `seccammi` handle.

The key is opaque to the HAL, is not persisted, and is used only by the TA. HAT
MAC validation happens outside this HAL process.

### Command framing

All face commands use a `0x418`-byte request and a `0x408`-byte response. The
command is little-endian at offset `0`; command-specific arguments begin at
offset `8`. Response `status` is a little-endian `i32` at offset `0`; zero means
success unless noted otherwise.

### Face command map

| Command | Name | Request after `+0` | Response |
| --- | --- | --- | --- |
| `0x5201` | remove enrollments | `+4`: count, `+8`: i32 IDs | status |
| `0x5202` | get authenticator ID | none | status, i64 ID at `+8` |
| `0x5203` | invalidate authenticator ID | none | status, i64 new ID at `+8` |
| `0x5204` | get features | none | status, count `+4`, i32 features at `+8` |
| `0x5205` | set feature | feature `+8`, enabled `+12`, HAT `+16` | status |
| `0x5206` | enumerate enrollments | none | status, count `+4`, i32 IDs at `+8` |
| `0x5207` | set active user | sensor ID `+8`, user ID `+12` | status, secure-camera flag at `+8` |
| `0x5208` | generate challenge | none | status, i64 challenge at `+8` |
| `0x5209` | revoke challenge | i64 challenge `+8` | status |
| `0x520a` | enroll start | type `+8`, feature count `+12`, features `+16`, HAT after | status |
| `0x520b` | enroll end | none | status, i32 enrollment result at `+8` |
| `0x520c` | authenticate start | none | status; see mapping below |
| `0x520d` | authenticate end | none | status, enrollment ID `+8`, HAT `+0x13` |
| `0x520e` | reset lockout | HAT `+8` | status |
| `0x520f` | process frame | none; uses shared buffer metadata | status, vendor info at `+8` |

Features are encoded as `0 = REQUIRE_ATTENTION`, `1 =
REQUIRE_DIVERSE_POSES`, and `2 = DEBUG`. `enroll_start` success is reported as
`0x778899`; `enroll_end` failure is reported as `0x876543`, otherwise the value
at response `+8` is the enrollment ID.

`authenticate_start` status mapping used by `src/service.rs`:

| TA status | HAL constant | Framework callback |
| --- | --- | --- |
| `0` | `AUTHENTICATE_CONTINUE` | Start camera/frame loop |
| `3` | `AUTHENTICATE_SUCCESS` | `onLockoutTimed(value)` |
| `4` | `AUTHENTICATE_RETRY` | `onLockoutPermanent()` |
| other | `FAILED` | `onError(UNABLE_TO_PROCESS)` |

Despite the constant names, statuses 3 and 4 are interpreted as lockout
conditions in the session implementation.

`process_frame` response status selects the frame action:

| Status | HAL constant | Action |
| --- | --- | --- |
| `0` | `FRAME_FINISHED` | End enrollment/authentication loop |
| non-zero | `FRAME_PROCESSING` | Emit frame callback and continue |

Vendor info from response `+8` is passed through as `BaseFrame.vendorCode` and
as the lockout duration where applicable.

### Hardware auth token encoding

The framework’s `HardwareAuthToken` is packed into 69 bytes (`0x45`) before
being sent to the TA:

| Offset | Size | Field |
| --- | --- | --- |
| `0` | 1 | reserved/version byte, written as `0` |
| `1` | 8 | `challenge` (i64 LE) |
| `9` | 8 | `userId` (i64 LE) |
| `17` | 8 | `authenticatorId` (i64 LE) |
| `25` | 4 | `authenticatorType` (i32 LE) |
| `29` | 8 | `timestamp.milliSeconds` (i64 LE) |
| `37` | 32 | `mac` |

The reverse parser reads the same fields from TA responses. A token with a MAC
length other than 32 bytes is rejected.

## Binder and AIDL binding

The Xiaomi interface sources are kept in
`aidl/vendor/xiaomi/hardware/seccam/`. The Rust AIDL bindings in
`src/gen/android` and `src/gen/vendor` are generated binder code, checked in
because the repository does not run an AIDL generator at build time. Android
framework AIDL types come from the platform interface definitions; only their
generated bindings are vendored here. `src/lib.rs` mounts each file with
`#[path = ...]` and re-exports the mangled names through `pub mod mangled`.

| Interface | Version | Hash |
| --- | --- | --- |
| `android.hardware.biometrics.face.IFace` | 3 | `fca1ab84dda6c013b251270d848eb6d964a6d765` |
| `android.hardware.biometrics.face.ISession` | 3 | `fca1ab84dda6c013b251270d848eb6d964a6d765` |
| `android.hardware.biometrics.face.ISessionCallback` | 3 | `fca1ab84dda6c013b251270d848eb6d964a6d765` |
| `vendor.xiaomi.hardware.seccam.IMiSecCam` | 1 | `a8daa897df4ec2807a6b097ce844910c7cd1a81c` |
| `vendor.xiaomi.hardware.seccam.IMiSecCamCallback` | 1 | `a8daa897df4ec2807a6b097ce844910c7cd1a81c` |

`declare_binder_interface!` emits the `Bn*` native and `Bp*` proxy types with
VINTF stability. `main.rs` creates `BnFace` and `BnMiSecCam` objects through
`new_binder` and registers them with `binder::add_service`.

### Vendored `binder_ndk_sys`

`vendor/binder_ndk_sys` is a patched copy of `binder_ndk_sys` 0.2.0. Its build
script:

1. Reads `src/symbols.txt`.
2. Generates a target-specific stub `libbinder_ndk` crate that exports those
   symbols.
3. Compiles the stub with the same Rust target.
4. Emits the link search path and `-lbinder_ndk`.
5. Runs `bindgen` over `src/BinderBindings.hpp` with the checked-in NDK and
   platform headers.

The stub exists to satisfy the linker for the target build; the device’s Binder
NDK implementation provides the actual runtime symbols. The root
`Cargo.toml` uses both a path dependency and `[patch.crates-io]` so the
transitive `binder_ndk` dependency resolves to this vendored copy.

## `IMiSecCam` compatibility service

`src/seccam.rs` registers the Xiaomi secure-camera Binder endpoint expected by
vendor components. It implements the interface shape but not the secure-camera
pipeline:

| Method | Behavior |
| --- | --- |
| `getVersion(versionType)` | Returns `300` |
| `initSecCam(handle)` | Returns `-14` (`ERR_TA_UNAVAILABLE`) |
| `openSecCam(cameraId, callback)` | Stores callback, returns `-3` (`ERR_BUSY`) |
| `getSecImg(index, handle)` | Returns `-14` |
| `closeSecCam()` | Clears callback, returns `0` |

The Face HAL uses Camera2 secure buffers directly and does not depend on this
stub for enrollment or authentication. `IMiSecCam` is present so clients that
probe the vendor service do not fail service discovery.

## Building

Requirements:

- Rust with Edition 2024 support (Rust 1.85 or newer)
- Android NDK r28 (or a compatible NDK with API 34 clang wrappers)
- `libclang` for the vendored `bindgen` build
- `cargo` available in `PATH` while the build script compiles its stub
- `aarch64-linux-android` Rust target

```sh
rustup target add aarch64-linux-android

export ANDROID_NDK_ROOT="$HOME/android-ndk-r28"
export LIBCLANG_PATH="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/lib"
export BINDGEN_EXTRA_CLANG_ARGS="--target=aarch64-linux-android34 --sysroot=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/sysroot"

cargo build --release --target aarch64-linux-android
```

The linker is selected through `.cargo/config.toml`. Create it locally; the
repository ignores the machine-specific file and ships
`.cargo/config.toml.example`:

```toml
[target.aarch64-linux-android]
linker = "/path/to/android-ndk-r28/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android34-clang"
```

Outputs:

```text
target/aarch64-linux-android/release/mifaced
target/aarch64-linux-android/release/ext_cmd
target/aarch64-linux-android/release/test_client
```

`mifaced` is the HAL service. The two auxiliary binaries are optional diagnostic
tools and are not required at runtime.

## Deployment

The stock firmware keeps the vendor HAL at `/odm/bin/hw/mifaced` on an EROFS
partition. A non-persistent deployment bind-mounts the new binary over it:

```sh
adb push target/aarch64-linux-android/release/mifaced /data/local/tmp/mifaced-rust
adb shell su -c 'chmod 755 /data/local/tmp/mifaced-rust'
adb shell su -c 'chcon u:object_r:hal_miface_default_exec:s0 /data/local/tmp/mifaced-rust'
adb shell su -c 'stop vendor.miface'
adb shell su -c 'umount /odm/bin/hw/mifaced 2>/dev/null'
adb shell su -c 'mount --bind /data/local/tmp/mifaced-rust /odm/bin/hw/mifaced'
adb shell su -c 'start vendor.miface'
```

The existing init service is `vendor.miface`. The binary must run with the
SELinux label and process context expected by that service. The bind mount and
the process state are lost on reboot.

The device must already provide:

- the `seccammi` and `keymaster64` TA firmware;
- a working `libQSEEComAPI.so`;
- the vendor Camera2 NDK provider;
- permission for the face HAL domain to access camera, QSEECom, and firmware;
- the stock face HAL init service and its dependency ordering.

No TA image, firmware file, signing key, or vendor library is installed by this
repository.

## Diagnostics

Logcat tag: `mifaced`.

```sh
adb logcat -s mifaced
```

`ext_cmd` initializes the TA, sets active user 8/0, generates and revokes a
challenge, and prints features, enrollment count, and authenticator ID:

```sh
adb push target/aarch64-linux-android/release/ext_cmd /data/local/tmp/
adb shell su -c /data/local/tmp/ext_cmd
```

`test_client` connects to `IFace/default`, reads sensor properties, creates a
session, requests enrollment enumeration, and closes the session. It logs all
`ISessionCallback` events:

```sh
adb push target/aarch64-linux-android/release/test_client /data/local/tmp/
adb shell su -c /data/local/tmp/test_client
```

If `/data/local/tmp/camtest` exists, `mifaced` opens a secure camera once during
startup and logs the result before registering Binder services. This is a
bring-up hook; remove the marker to disable it.

`src/ta.rs` contains hexadecimal request/response logging at WARN level. It is
useful for TA ABI bring-up but is noisy; disable or remove it for production
builds.

## Design constraints and limitations

- The implementation is specific to `peridot` firmware and its vendor TA ABI.
- Sensor ID `8`, preview geometry, feature limits, and camera selection are
  fixed in source.
- The first front-facing camera is selected; there is no multi-camera or
  external-camera support.
- Capture is fixed at `640x480` YUV420 with a four-image reader.
- `getEnrollmentConfig` returns no stage configuration.
- `detectInteraction` is unsupported.
- Secure camera is selected by the TA’s `set_active_user` response; the HAL does
  not maintain a separate policy database.
- The non-secure path converts YUV420 to NV12 in userspace; the secure path
  passes a protected buffer fd and never maps pixels.
- TA and camera access are process-global serialized resources.
- Fixed timeouts: 60 seconds for enrollment, 5 seconds for authentication.
- `IMiSecCam` is a service-discovery stub, not a functioning secure-camera
  implementation.
- The checked-in AIDL bindings are fixed to the version/hash values listed
  above; changing them requires regenerating the binding files.
- The proprietary TA behavior (template storage, matching thresholds, lockout
  policy, HAT MAC) is not visible in this repository and is trusted as-is.

## Security model

Trust boundaries:

- **Framework to HAL**: Binder AIDL. The HAL validates HAT MAC length and
  command framing, but does not authenticate the caller beyond normal Binder
  service policy.
- **HAL to TEE**: QSEECom. The TA owns templates and performs matching. The HAL
  supplies frames or secure-buffer fds and receives status plus HAT.
- **Keymaster to seccammi**: The auth-token key is fetched once at startup and
  forwarded as an opaque blob. It is never written to disk.
- **Camera provider to HAL**: Secure frames use protected `AHardwareBuffer`
  objects; the HAL only forwards the native-handle fd to the TA.

The HAL does not store biometric data, user credentials, or cryptographic keys.
It runs as the vendor face HAL and therefore requires the platform’s normal
SELinux and Binder permissions for camera, QSEECom, and firmware access.

## License and credits

No license file is currently included for this project. Add an explicit license
before redistributing it. The vendored `binder_ndk_sys` crate is Apache-2.0, and
the checked-in AIDL bindings derive from Android interface definitions.
