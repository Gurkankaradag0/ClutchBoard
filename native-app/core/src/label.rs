//! Text for the UI as translation keys. The UI shows `t(key, args)` and falls back to `fallback`
//! when there is no key or no translation.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Label {
    pub key: Option<String>,
    pub args: Vec<(&'static str, String)>,
    pub fallback: String,
}

impl Label {
    pub fn key(key: impl Into<String>) -> Self {
        let key = key.into();
        Self { fallback: key.clone(), key: Some(key), args: Vec::new() }
    }

    pub fn raw(text: impl Into<String>) -> Self {
        Self { key: None, args: Vec::new(), fallback: text.into() }
    }

    pub fn arg(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }
}
