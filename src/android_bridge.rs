//! Access the current NativeActivity from Rust worker threads.
use anyhow::{Context, Result};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject, JValue},
};
use std::sync::OnceLock;

struct Bridge {
    vm: JavaVM,
    activity: GlobalRef,
}
static BRIDGE: OnceLock<Bridge> = OnceLock::new();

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

/// The device's API level, or `None` before the activity bridge exists.
pub(crate) fn api_level() -> Option<i32> {
    with_env(|env, _| {
        let level = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?;
        Ok(level.i()?)
    })
    .ok()
}

/// Attaches the calling thread to the Java VM for the rest of its life.
///
/// prism asks native threads to attach themselves before any backend call, and
/// the speech worker is not a Java thread.
pub(crate) fn attach_thread() -> bool {
    BRIDGE.get().is_some_and(|bridge| {
        bridge
            .vm
            .attach_current_thread_permanently()
            .is_ok()
    })
}

/// Hands prism the application context that its merged manifest provider would
/// otherwise supply. This build does not merge the AAR manifest, so the library
/// would throw from every backend until this runs.
pub(crate) fn set_prism_context() -> Result<()> {
    with_env(|env, activity| {
        let context = env
            .call_method(
                activity.as_obj(),
                "getApplicationContext",
                "()Landroid/content/Context;",
                &[],
            )?
            .l()?;
        env.call_static_method(
            "com/github/ethindp/prism/PrismContext",
            "set",
            "(Landroid/content/Context;)V",
            &[JValue::Object(&context)],
        )?;
        Ok(())
    })
}
