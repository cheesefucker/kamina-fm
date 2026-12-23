// Copyright 2017 Avraham Weinstock
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
// http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Kamina: the original only wraps smithay-clipboard. This version adds drag and drop, and pens.
//! Some compositors (Hyprland) talk to the first data device of a program only, so drag
//! and drop and reading the clipboard have to share one, created before smithay's.

pub mod dnd;
mod pen;

use std::error::Error;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

pub struct Clipboard {
    // Dropped first: its thread must be gone before the display is closed.
    device: Option<dnd::Worker>,
    context: Arc<Mutex<smithay_clipboard::Clipboard>>,
}

impl Clipboard {
    /// # Safety
    /// `display` must be a valid `wl_display` that outlives the clipboard.
    pub unsafe fn connect(display: *mut c_void) -> Clipboard {
        let device = unsafe { dnd::Worker::start(display) };
        let context = Arc::new(Mutex::new(unsafe { smithay_clipboard::Clipboard::new(display) }));
        Clipboard { device, context }
    }

    pub fn read(&self) -> Result<String, Box<dyn Error>> {
        if let Some(text) = self.device.as_ref().and_then(|d| d.selection()) {
            return Ok(text);
        }
        Ok(self.context.lock().unwrap().load()?)
    }

    pub fn read_primary(&self) -> Result<String, Box<dyn Error>> {
        Ok(self.context.lock().unwrap().load_primary()?)
    }

    pub fn write(&mut self, data: String) -> Result<(), Box<dyn Error>> {
        self.context.lock().unwrap().store(data);
        Ok(())
    }

    pub fn write_primary(&mut self, data: String) -> Result<(), Box<dyn Error>> {
        self.context.lock().unwrap().store_primary(data);
        Ok(())
    }
}
