//! The system clipboard: `arboard` on a desktop; in a browser,
//! `navigator.clipboard.writeText` for copying, and pasting what the game
//! itself copied (reading the browser's clipboard needs a permission
//! prompt and can't be waited for).

#[cfg(not(target_arch = "wasm32"))]
pub struct Clipboard(arboard::Clipboard);

#[cfg(not(target_arch = "wasm32"))]
impl Clipboard {
    pub fn new() -> Result<Clipboard, String> {
        arboard::Clipboard::new()
            .map(Clipboard)
            .map_err(|e| e.to_string())
    }

    pub fn get_text(&mut self) -> Result<String, String> {
        self.0.get_text().map_err(|e| e.to_string())
    }

    pub fn set_text(&mut self, text: impl Into<String>) -> Result<(), String> {
        self.0.set_text(text.into()).map_err(|e| e.to_string())
    }
}

#[cfg(target_arch = "wasm32")]
pub struct Clipboard(String);

#[cfg(target_arch = "wasm32")]
impl Clipboard {
    pub fn new() -> Result<Clipboard, String> {
        Ok(Clipboard(String::new()))
    }

    pub fn get_text(&mut self) -> Result<String, String> {
        Ok(self.0.clone())
    }

    pub fn set_text(&mut self, text: impl Into<String>) -> Result<(), String> {
        self.0 = text.into();
        if let Some(window) = web_sys::window() {
            let _ = window.navigator().clipboard().write_text(&self.0);
        }
        Ok(())
    }
}
