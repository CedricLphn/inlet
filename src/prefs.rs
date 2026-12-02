#[cfg(test)]
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSUserDefaults, NSString};

use crate::model::AppState;

pub trait PrefsStore {
    fn get_string(&self, key: &str) -> Option<String>;
    fn set_string(&self, key: &str, value: &str);
    fn get_f64(&self, key: &str) -> Option<f64>;
    fn set_f64(&self, key: &str, value: f64);
    fn get_bool(&self, key: &str) -> Option<bool>;
    fn set_bool(&self, key: &str, value: bool);
}

const KEY_DEVICE: &str = "selectedDeviceID";
const KEY_AUDIO: &str = "selectedAudioID";
const KEY_FORMAT_WIDTH: &str = "formatWidth";
const KEY_FORMAT_HEIGHT: &str = "formatHeight";
const KEY_FORMAT_FPS: &str = "formatFps";
const KEY_VOLUME: &str = "volume";
const KEY_MUTED: &str = "muted";

pub fn load(store: &impl PrefsStore) -> AppState {
    let selected_format = match (
        store.get_f64(KEY_FORMAT_WIDTH),
        store.get_f64(KEY_FORMAT_HEIGHT),
        store.get_f64(KEY_FORMAT_FPS),
    ) {
        (Some(width), Some(height), Some(fps)) => Some((width as i32, height as i32, fps)),
        _ => None,
    };

    AppState {
        selected_device: store.get_string(KEY_DEVICE).filter(|value| !value.is_empty()),
        selected_format,
        selected_audio: store.get_string(KEY_AUDIO).filter(|value| !value.is_empty()),
        volume: store.get_f64(KEY_VOLUME).map(|value| value as f32).unwrap_or(1.0),
        muted: store.get_bool(KEY_MUTED).unwrap_or(false),
    }
}

pub fn save(store: &impl PrefsStore, state: &AppState) {
    match &state.selected_device {
        Some(device) => store.set_string(KEY_DEVICE, device),
        None => store.set_string(KEY_DEVICE, ""),
    }
    match &state.selected_audio {
        Some(audio) => store.set_string(KEY_AUDIO, audio),
        None => store.set_string(KEY_AUDIO, ""),
    }
    if let Some((width, height, fps)) = state.selected_format {
        store.set_f64(KEY_FORMAT_WIDTH, f64::from(width));
        store.set_f64(KEY_FORMAT_HEIGHT, f64::from(height));
        store.set_f64(KEY_FORMAT_FPS, fps);
    }
    store.set_f64(KEY_VOLUME, f64::from(state.volume));
    store.set_bool(KEY_MUTED, state.muted);
}

pub struct UserDefaultsStore {
    defaults: Retained<NSUserDefaults>,
}

impl UserDefaultsStore {
    pub fn new() -> Self {
        Self {
            defaults: NSUserDefaults::standardUserDefaults(),
        }
    }
}

fn key(name: &str) -> Retained<NSString> {
    NSString::from_str(name)
}

impl PrefsStore for UserDefaultsStore {
    fn get_string(&self, name: &str) -> Option<String> {
        self.defaults
            .stringForKey(&key(name))
            .map(|value| value.to_string())
            .filter(|value| !value.is_empty())
    }

    fn set_string(&self, name: &str, value: &str) {
        let string = NSString::from_str(value);
        let object = unsafe { &*(&*string as *const NSString as *const AnyObject) };
        unsafe {
            self.defaults
                .setObject_forKey(Some(object), &key(name));
        }
    }

    fn get_f64(&self, name: &str) -> Option<f64> {
        self.defaults
            .objectForKey(&key(name))
            .map(|_| self.defaults.doubleForKey(&key(name)))
    }

    fn set_f64(&self, name: &str, value: f64) {
        self.defaults.setDouble_forKey(value, &key(name));
    }

    fn get_bool(&self, name: &str) -> Option<bool> {
        self.defaults
            .objectForKey(&key(name))
            .map(|_| self.defaults.boolForKey(&key(name)))
    }

    fn set_bool(&self, name: &str, value: bool) {
        self.defaults.setBool_forKey(value, &key(name));
    }
}

#[cfg(test)]
pub struct MemoryStore {
    values: std::cell::RefCell<HashMap<String, StoredValue>>,
}

#[cfg(test)]
#[derive(Clone)]
enum StoredValue {
    String(String),
    Number(f64),
    Flag(bool),
}

#[cfg(test)]
impl MemoryStore {
    pub fn new() -> Self {
        Self {
            values: std::cell::RefCell::new(HashMap::new()),
        }
    }
}

#[cfg(test)]
impl PrefsStore for MemoryStore {
    fn get_string(&self, name: &str) -> Option<String> {
        match self.values.borrow().get(name) {
            Some(StoredValue::String(value)) => Some(value.clone()),
            _ => None,
        }
    }

    fn set_string(&self, name: &str, value: &str) {
        self.values
            .borrow_mut()
            .insert(name.to_string(), StoredValue::String(value.to_string()));
    }

    fn get_f64(&self, name: &str) -> Option<f64> {
        match self.values.borrow().get(name) {
            Some(StoredValue::Number(value)) => Some(*value),
            _ => None,
        }
    }

    fn set_f64(&self, name: &str, value: f64) {
        self.values
            .borrow_mut()
            .insert(name.to_string(), StoredValue::Number(value));
    }

    fn get_bool(&self, name: &str) -> Option<bool> {
        match self.values.borrow().get(name) {
            Some(StoredValue::Flag(value)) => Some(*value),
            _ => None,
        }
    }

    fn set_bool(&self, name: &str, value: bool) {
        self.values
            .borrow_mut()
            .insert(name.to_string(), StoredValue::Flag(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_returns_defaults_when_empty() {
        let store = MemoryStore::new();
        let state = load(&store);

        assert_eq!(state.selected_device, None);
        assert_eq!(state.selected_format, None);
        assert_eq!(state.volume, 1.0);
        assert!(!state.muted);
    }

    #[test]
    fn save_then_load_round_trips() {
        let store = MemoryStore::new();
        let state = AppState {
            selected_device: Some("device-1".to_string()),
            selected_format: Some((1920, 1080, 60.0)),
            selected_audio: Some("audio-1".to_string()),
            volume: 0.42,
            muted: true,
        };

        save(&store, &state);
        let loaded = load(&store);

        assert_eq!(loaded.selected_device.as_deref(), Some("device-1"));
        assert_eq!(loaded.selected_format, Some((1920, 1080, 60.0)));
        assert_eq!(loaded.selected_audio.as_deref(), Some("audio-1"));
        assert!((loaded.volume - 0.42).abs() < f32::EPSILON);
        assert!(loaded.muted);
    }

    #[test]
    fn load_ignores_partial_format() {
        let store = MemoryStore::new();
        store.set_f64(KEY_FORMAT_WIDTH, 1920.0);

        assert_eq!(load(&store).selected_format, None);
    }

    #[test]
    fn empty_device_id_loads_as_none() {
        let store = MemoryStore::new();
        store.set_string(KEY_DEVICE, "");

        assert_eq!(load(&store).selected_device, None);
    }
}
