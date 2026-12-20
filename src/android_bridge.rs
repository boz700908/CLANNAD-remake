//! Access the current NativeActivity from Rust worker threads.
use anyhow::{Context, Result};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject},
};
use std::sync::OnceLock;

struct Bridge {
    vm: JavaVM,
    activity: GlobalRef,
}
static BRIDGE: OnceLock<Bridge> = OnceLock::new();
static ACCESSIBILITY_NATIVE_WINDOW: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
pub(crate) fn accessibility_native_window_open() -> bool {
    cfg!(feature = "accessibility")
        && ACCESSIBILITY_NATIVE_WINDOW.load(std::sync::atomic::Ordering::Acquire)
}
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_accessibilityNativeWindowChanged(
    _env: JNIEnv,
    _class: jni::objects::JClass,
    blocked: jni::sys::jboolean,
) {
    ACCESSIBILITY_NATIVE_WINDOW.store(blocked != 0, std::sync::atomic::Ordering::Release);
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_openingPortrait(
    env: JNIEnv,
    _class: jni::objects::JClass,
) -> jni::sys::jbyteArray {
    env.byte_array_from_slice(crate::render::OPENING_NAGISA_A)
        .map_or(std::ptr::null_mut(), |bytes| bytes.into_raw())
}

pub(crate) fn with_env<T>(f: impl FnOnce(&mut JNIEnv, &GlobalRef) -> Result<T>) -> Result<T> {
    let bridge = BRIDGE.get().context("Android activity is unavailable")?;
    let mut env = bridge.vm.attach_current_thread()?;
    let result = env.with_local_frame(16, |env| f(env, &bridge.activity));
    // A failed Java read must not poison the attached background thread.
    if env.exception_check()? {
        env.exception_clear()?;
    }
    result
}

pub(crate) fn prepare_exit() {
    let _ = with_env(|env, activity| {
        env.call_method(activity.as_obj(), "a11yPrepareExit", "()V", &[])?;
        Ok(())
    });
}

/// Keep a Rust worker attached across a batch of document operations.
/// Nested with_env calls still release their local references after each call.
pub(crate) fn attach_worker() -> Result<jni::AttachGuard<'static>> {
    let bridge = BRIDGE.get().context("Android activity is unavailable")?;
    Ok(bridge.vm.attach_current_thread()?)
}

pub(crate) fn init(app: &android_activity::AndroidApp) -> Result<()> {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast())? };
    let activity = {
        let env = vm.attach_current_thread()?;
        // Copy the activity's borrowed global reference; never delete the original.
        let object = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        env.new_global_ref(object)?
    };
    let _ = BRIDGE.set(Bridge { vm, activity });
    Ok(())
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_accessibilityEnabled(
    _env: JNIEnv,
    _class: jni::objects::JClass,
) -> jni::sys::jboolean {
    u8::from(cfg!(feature = "accessibility"))
}

#[derive(Clone, Copy)]
pub(crate) struct AccessibleTouch {
    pub id: u64,
    pub phase: u8,
    pub x: f32,
    pub y: f32,
    pub target: u64,
}
static ACCESSIBLE_TOUCH: std::sync::Mutex<Vec<AccessibleTouch>> = std::sync::Mutex::new(Vec::new());
pub(crate) fn take_accessible_touch() -> Vec<AccessibleTouch> {
    ACCESSIBLE_TOUCH
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "system" fn Java_org_springhill_clannadremake_GameActivity_accessibilitySubscreenTouch(
    _env: JNIEnv,
    _class: jni::objects::JClass,
    id: jni::sys::jlong,
    phase: jni::sys::jint,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
    target: jni::sys::jlong,
) {
    if cfg!(feature = "accessibility")
        && let Ok(mut pending) = ACCESSIBLE_TOUCH.lock()
    {
        pending.push(AccessibleTouch {
            id: id as u64,
            phase: phase as u8,
            x,
            y,
            target: target as u64,
        });
    }
}
