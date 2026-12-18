use gpui::{Bounds, NativeViewId, PaintNativeView, Rgba, ScaledPixels};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlCanvasElement, HtmlElement};

pub(super) struct NativeViews {
    pub(super) container: HtmlElement,
    css_scale: Cell<(f32, f32)>,
    views: RefCell<Vec<Weak<Attachment>>>,
}

struct Attachment {
    id: NativeViewId,
    host: HtmlElement,
    element: HtmlElement,
    placement: Cell<Option<Placement>>,
}

#[derive(Copy, Clone, PartialEq)]
struct Placement {
    bounds: Bounds<ScaledPixels>,
    clip: Bounds<ScaledPixels>,
    css_scale: (f32, f32),
    order: usize,
    background: Rgba,
}

impl NativeViews {
    pub(super) fn new(document: &Document, canvas: &HtmlCanvasElement) -> anyhow::Result<Self> {
        // A shared containing block keeps canvas and views aligned through safe
        // area changes and lets the browser fullscreen both layers together.
        let container = div(document)?;
        container
            .style()
            .set_css_text("position:relative;isolation:isolate;width:100%;height:100%");
        canvas
            .style()
            .set_property("position", "relative")
            .map_err(dom_error)?;
        canvas
            .replace_with_with_node_1(&container)
            .map_err(dom_error)?;
        container.append_child(canvas).map_err(dom_error)?;
        Ok(Self {
            container,
            css_scale: Cell::new((1., 1.)),
            views: RefCell::default(),
        })
    }

    pub(super) fn attach(
        &self,
        id: NativeViewId,
        element: HtmlElement,
    ) -> anyhow::Result<Box<dyn std::any::Any>> {
        anyhow::ensure!(
            element.parent_node().is_none(),
            "HTML element already has a parent"
        );
        let document = self
            .container
            .owner_document()
            .ok_or_else(|| anyhow::anyhow!("window has no document"))?;
        let host = div(&document)?;
        host.set_inert(true);
        host.style().set_css_text("display:none");
        host.append_child(&element).map_err(dom_error)?;
        self.container
            .insert_before(&host, self.container.last_child().as_ref())
            .map_err(dom_error)?;
        let view = Rc::new(Attachment {
            id,
            host,
            element,
            placement: Cell::new(None),
        });
        self.views.borrow_mut().push(Rc::downgrade(&view));
        Ok(Box::new(view))
    }

    // Device pixel ratio alone does not account for rounding, browser
    // emulation, or a backing texture clamped to the device's maximum size.
    pub(super) fn set_canvas_scale(&self, x: f32, y: f32) {
        self.css_scale.set((x, y));
    }

    pub(super) fn place(&self, visible: &[PaintNativeView]) -> bool {
        let mut views = self.views.borrow_mut();
        views.retain(|weak| {
            let Some(view) = weak.upgrade() else {
                return false;
            };
            let placement = visible
                .iter()
                .enumerate()
                .find(|(_, paint)| paint.id == view.id)
                .map(|(order, paint)| Placement {
                    bounds: paint.bounds,
                    clip: paint.bounds.intersect(&paint.content_mask.bounds),
                    css_scale: self.css_scale.get(),
                    order: visible.len() - order,
                    background: paint.background.into(),
                });
            if view.placement.replace(placement) != placement {
                view.place(placement);
            }
            true
        });
        !views.is_empty()
    }
}

impl Attachment {
    fn place(&self, placement: Option<Placement>) {
        let Some(Placement {
            bounds,
            clip,
            css_scale: (x, y),
            order,
            background,
        }) = placement
        else {
            self.host.style().set_css_text("display:none");
            return;
        };
        // Clip rather than resize the element when it scrolls out of view.
        self.host.style().set_css_text(&format!(
            "position:absolute;pointer-events:none;contain:strict;z-index:-{};\
             left:{}px;top:{}px;width:{}px;height:{}px;\
             clip-path:inset({}px {}px {}px {}px);background:#{:08x}",
            order,
            bounds.left().as_f32() * x,
            bounds.top().as_f32() * y,
            bounds.size.width.as_f32() * x,
            bounds.size.height.as_f32() * y,
            (clip.top() - bounds.top()).as_f32() * y,
            (bounds.right() - clip.right()).as_f32() * x,
            (bounds.bottom() - clip.bottom()).as_f32() * y,
            (clip.left() - bounds.left()).as_f32() * x,
            u32::from(background),
        ));
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        self.host.remove();
        self.element.remove();
    }
}

fn div(document: &Document) -> anyhow::Result<HtmlElement> {
    document
        .create_element("div")
        .map(|element| element.unchecked_into())
        .map_err(dom_error)
}

fn dom_error(error: wasm_bindgen::JsValue) -> anyhow::Error {
    anyhow::anyhow!("could not mount HTML element: {error:?}")
}
