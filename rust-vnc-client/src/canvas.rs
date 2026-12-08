use std::{cell::Cell, time::Duration};

use vnc::Rect;
use wasm_bindgen::{Clamped, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, CanvasRenderingContext2d, Document, HtmlCanvasElement, HtmlElement,
    ImageBitmap, ImageData,
};

#[derive(Debug)]
pub enum CanvasError {
    Js(JsValue),
    InvalidLength,
}

impl From<JsValue> for CanvasError {
    fn from(value: JsValue) -> Self {
        Self::Js(value)
    }
}

impl CanvasError {
    pub fn into_js(self) -> JsValue {
        match self {
            Self::Js(value) => value,
            Self::InvalidLength => JsValue::from_str("Invalid framebuffer rectangle size"),
        }
    }
}

pub struct Canvas {
    element: HtmlCanvasElement,
    context: CanvasRenderingContext2d,
    grayscale: Cell<bool>,
}

impl Canvas {
    pub fn new(grayscale: bool) -> Result<Self, JsValue> {
        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("No browser window is available"))?;
        let document: Document = window
            .document()
            .ok_or_else(|| JsValue::from_str("No browser document is available"))?;
        let element = document
            .get_element_by_id("vnc-canvas")
            .ok_or_else(|| JsValue::from_str("Missing VNC canvas element"))?
            .dyn_into::<HtmlCanvasElement>()?;
        let context = element
            .get_context("2d")?
            .ok_or_else(|| JsValue::from_str("Could not create a Canvas 2D context"))?
            .dyn_into::<CanvasRenderingContext2d>()?;
        Ok(Self {
            element,
            context,
            grayscale: Cell::new(grayscale),
        })
    }

    pub fn set_grayscale(&self, grayscale: bool) {
        self.grayscale.set(grayscale);
    }

    pub fn resize(&self, width: u32, height: u32) -> Result<(), JsValue> {
        if width == 0 || height == 0 {
            return Err(JsValue::from_str(
                "The VNC server returned an empty desktop",
            ));
        }
        if self.element.width() != width || self.element.height() != height {
            self.element.set_width(width);
            self.element.set_height(height);
            self.context.set_fill_style_str("#000000");
            self.context
                .fill_rect(0.0, 0.0, width as f64, height as f64);
        }
        Ok(())
    }

    pub fn draw(&self, rect: Rect, data: Vec<u8>) -> Result<(), CanvasError> {
        let pixel_count = rect.width as usize * rect.height as usize;
        if data.len() != pixel_count * 4 {
            return Err(CanvasError::InvalidLength);
        }
        let pixels = if self.grayscale.get() {
            crate::pixels::rgba_to_grayscale_rgba(&data)
        } else {
            data
        };
        let image = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&pixels),
            rect.width as u32,
            rect.height as u32,
        )?;
        self.context
            .put_image_data(&image, rect.x as f64, rect.y as f64)?;
        Ok(())
    }

    pub fn copy(&self, dst: Rect, src: Rect) -> Result<(), JsValue> {
        self.context
            .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                &self.element,
                src.x as f64,
                src.y as f64,
                src.width as f64,
                src.height as f64,
                dst.x as f64,
                dst.y as f64,
                dst.width as f64,
                dst.height as f64,
            )?;
        Ok(())
    }

    pub async fn jpeg(&self, rect: Rect, data: Vec<u8>) -> Result<(), JsValue> {
        let bytes = js_sys::Uint8Array::new_with_length(data.len() as u32);
        bytes.copy_from(&data);
        let parts = js_sys::Array::new();
        parts.push(&bytes);
        let options = BlobPropertyBag::new();
        options.set_type("image/jpeg");
        let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("No browser window is available"))?;
        let promise = window.create_image_bitmap_with_blob(&blob)?;
        let value = JsFuture::from(promise).await?;
        let bitmap = value.dyn_into::<ImageBitmap>()?;
        self.context.draw_image_with_image_bitmap_and_dw_and_dh(
            &bitmap,
            rect.x as f64,
            rect.y as f64,
            rect.width as f64,
            rect.height as f64,
        )?;
        bitmap.close();
        Ok(())
    }

    pub fn cursor(&self, rect: Rect, data: Vec<u8>) -> Result<(), JsValue> {
        if rect.width == 0 || rect.height == 0 {
            let element: HtmlElement = self.element.clone().dyn_into()?;
            element.style().set_property("cursor", "default")?;
            return Ok(());
        }
        let expected = rect.width as usize * rect.height as usize * 4;
        if data.len() != expected {
            return Err(JsValue::from_str("Invalid cursor bitmap size"));
        }
        let data = if self.grayscale.get() {
            crate::pixels::rgba_to_grayscale_rgba(&data)
        } else {
            data
        };

        let window =
            web_sys::window().ok_or_else(|| JsValue::from_str("No browser window is available"))?;
        let document: Document = window
            .document()
            .ok_or_else(|| JsValue::from_str("No browser document is available"))?;
        let cursor_canvas = document
            .create_element("canvas")?
            .dyn_into::<HtmlCanvasElement>()?;
        cursor_canvas.set_width(rect.width as u32);
        cursor_canvas.set_height(rect.height as u32);
        let context = cursor_canvas
            .get_context("2d")?
            .ok_or_else(|| JsValue::from_str("Could not create a cursor canvas"))?
            .dyn_into::<CanvasRenderingContext2d>()?;
        let image = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&data),
            rect.width as u32,
            rect.height as u32,
        )?;
        context.put_image_data(&image, 0.0, 0.0)?;
        let url = cursor_canvas.to_data_url()?;
        let element: HtmlElement = self.element.clone().dyn_into()?;
        element
            .style()
            .set_property("cursor", &format!("url({url}) {} {}, auto", rect.x, rect.y))?;
        Ok(())
    }
}

pub async fn decode_jpeg_with_deadline(
    canvas: &Canvas,
    rect: Rect,
    data: Vec<u8>,
) -> Result<(), JsValue> {
    tokio_with_wasm::time::timeout(Duration::from_secs(5), canvas.jpeg(rect, data))
        .await
        .map_err(|_| JsValue::from_str("Timed out decoding a JPEG rectangle"))?
}
