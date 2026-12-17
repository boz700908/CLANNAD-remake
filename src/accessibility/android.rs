//! JNI calls are small, synchronous requests; synthesis lives on Android's UI thread.
use super::Completion;
use jni::objects::{JObject, JValue};
#[derive(Default)]
pub struct Backend {
    id: i64,
    submitted: bool,
}
impl Backend {
    pub fn speak(&mut self, text: &str) -> bool {
        self.id = self.id.wrapping_add(1);
        let id = self.id;
        let accepted = crate::android_bridge::with_env(|env, activity| {
            let text = env.new_string(text)?;
            Ok(env
                .call_method(
                    activity.as_obj(),
                    "a11ySpeak",
                    "(Ljava/lang/String;J)Z",
                    &[JValue::Object(&JObject::from(text)), JValue::Long(id)],
                )?
                .z()?)
        })
        .unwrap_or(false);
        self.submitted = accepted;
        accepted
    }
    pub fn stop(&mut self) {
        self.submitted = false;
        let _ = crate::android_bridge::with_env(|env, activity| {
            env.call_method(activity.as_obj(), "a11yStop", "()V", &[])?;
            Ok(())
        });
    }
    pub fn completion(&mut self) -> Completion {
        if !self.submitted {
            return Completion::Unavailable;
        }
        crate::android_bridge::with_env(|env, activity| {
            Ok(
                match env
                    .call_method(
                        activity.as_obj(),
                        "a11yStatus",
                        "(J)I",
                        &[JValue::Long(self.id)],
                    )?
                    .i()?
                {
                    0 | 1 => Completion::Speaking,
                    2 => Completion::Finished,
                    _ => Completion::Unavailable,
                },
            )
        })
        .unwrap_or(Completion::Unavailable)
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        self.stop();
    }
}
