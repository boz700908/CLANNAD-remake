//! Clipboard access uses platform APIs, never a shell command.
#[derive(Default)]
pub struct Clipboard {
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    native: Option<arboard::Clipboard>,
}
impl Clipboard {
    pub fn copy(&mut self, text: &str, append: bool) -> Result<(), String> {
        let value = if append {
            let previous = self.read()?;
            if previous.is_empty() {
                text.into()
            } else {
                format!("{previous}\n{text}")
            }
        } else {
            text.into()
        };
        self.write(&value)
    }
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    fn native(&mut self) -> Result<&mut arboard::Clipboard, String> {
        if self.native.is_none() {
            self.native = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        Ok(self.native.as_mut().unwrap())
    }
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    pub fn read(&mut self) -> Result<String, String> {
        self.native()?.get_text().map_err(|e| e.to_string())
    }
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    pub fn write(&mut self, text: &str) -> Result<(), String> {
        self.native()?.set_text(text).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    pub fn read(&mut self) -> Result<String, String> {
        crate::android_bridge::with_env(|env, activity| {
            let value = env
                .call_method(
                    activity.as_obj(),
                    "a11yClipboard",
                    "()Ljava/lang/String;",
                    &[],
                )?
                .l()?;
            let string = jni::objects::JString::from(value);
            Ok(env.get_string(&string)?.into())
        })
        .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    pub fn write(&mut self, text: &str) -> Result<(), String> {
        crate::android_bridge::with_env(|env, activity| {
            let value = env.new_string(text)?;
            env.call_method(
                activity.as_obj(),
                "a11ySetClipboard",
                "(Ljava/lang/String;)V",
                &[jni::objects::JValue::Object(&jni::objects::JObject::from(
                    value,
                ))],
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())
    }
    #[cfg(all(target_os = "ios", feature = "accessibility"))]
    pub fn read(&mut self) -> Result<String, String> {
        super::backend::clipboard_read()
    }
    #[cfg(all(target_os = "ios", feature = "accessibility"))]
    pub fn write(&mut self, text: &str) -> Result<(), String> {
        super::backend::clipboard_write(text)
    }
    #[cfg(any(
        not(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos",
            target_os = "android",
            target_os = "ios"
        )),
        all(target_os = "ios", not(feature = "accessibility"))
    ))]
    pub fn read(&mut self) -> Result<String, String> {
        Err("此平台的剪贴板不可用".into())
    }
    #[cfg(any(
        not(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos",
            target_os = "android",
            target_os = "ios"
        )),
        all(target_os = "ios", not(feature = "accessibility"))
    ))]
    pub fn write(&mut self, _: &str) -> Result<(), String> {
        Err("此平台的剪贴板不可用".into())
    }
}
