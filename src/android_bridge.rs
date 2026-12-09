//! Access the current NativeActivity from Rust worker threads.
use anyhow::{Context, Result};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JValue},
};
use std::sync::OnceLock;

struct Bridge {
    vm: JavaVM,
    activity: GlobalRef,
}
static BRIDGE: OnceLock<Bridge> = OnceLock::new();

/// The game's own speech bridge, kept alive for the whole process.
///
/// A worker thread that attaches itself to the VM cannot look application
/// classes up with `FindClass`, so the class is resolved once, while the
/// activity is being created, and held here.
static SPEECH: OnceLock<GlobalRef> = OnceLock::new();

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
    {
        let mut env = vm.attach_current_thread()?;
        // Resolved on the thread that created the activity, where the
        // application class loader is the one in effect.
        if let Ok(class) = env.find_class("org/springhill/clannadremake/SpeechBridge") {
            if let Ok(class) = env.new_global_ref(class) {
                let _ = SPEECH.set(class);
            }
        }
    }
    let _ = BRIDGE.set(Bridge { vm, activity });
    Ok(())
}

/// The speech bridge class, or `None` when it could not be resolved.
///
/// The global reference keeps the class loaded for the life of the process,
/// which is what makes handing out a `'static` handle sound.
pub(crate) fn speech_class() -> Option<JClass<'static>> {
    SPEECH
        .get()
        .map(|class| unsafe { JClass::from_raw(class.as_obj().as_raw()) })
}

/// Attaches the calling thread to the Java VM for the rest of its life.
///
/// The speech worker is not a Java thread, and every call it makes into the
/// bridge needs an attached thread.
pub(crate) fn attach_thread() -> bool {
    BRIDGE.get().is_some_and(|bridge| {
        bridge
            .vm
            .attach_current_thread_permanently()
            .is_ok()
    })
}

/// Hands the speech bridge the application context it cannot get on its own.
pub(crate) fn install_speech() -> Result<()> {
    let class = speech_class().context("Speech bridge is unavailable")?;
    with_env(move |env, activity| {
        let context = env
            .call_method(
                activity.as_obj(),
                "getApplicationContext",
                "()Landroid/content/Context;",
                &[],
            )?
            .l()?;
        env.call_static_method(
            class,
            "install",
            "(Landroid/content/Context;)V",
            &[JValue::Object(&context)],
        )?;
        Ok(())
    })
}
