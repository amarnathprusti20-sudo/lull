//! DirectComposition tree for the main window. WebView2 renders each view
//! into a visual here (visual hosting), which is what lets the page be a
//! rounded card and lets the UI page draw over it.

use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::DirectComposition::{
            DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionRectangleClip,
            IDCompositionTarget, IDCompositionVisual2,
        },
    },
    core::Result,
};

pub struct Compositor {
    device: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
}

/// A visual with a position and a rounded clip. Children are placed inside it.
pub struct Layer {
    pub(crate) visual: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
}

impl Compositor {
    pub fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let device: IDCompositionDesktopDevice = DCompositionCreateDevice2(None)?;
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let root = device.CreateVisual()?;
            target.SetRoot(&root)?;
            Ok(Self {
                device,
                _target: target,
                root,
            })
        }
    }

    /// A new layer on top of every existing one.
    pub fn layer(&self) -> Result<Layer> {
        unsafe {
            let visual = self.device.CreateVisual()?;
            let clip = self.device.CreateRectangleClip()?;
            visual.SetClip(&clip)?;
            // With no reference visual, insertAbove=false puts it on top.
            self.root.AddVisual(&visual, false, None)?;
            Ok(Layer { visual, clip })
        }
    }

    /// A fresh visual inside `layer`, for one view to render into.
    pub fn child(&self, layer: &Layer) -> Result<IDCompositionVisual2> {
        unsafe {
            let v = self.device.CreateVisual()?;
            layer.visual.AddVisual(&v, false, None)?;
            Ok(v)
        }
    }

    pub fn commit(&self) {
        unsafe {
            let _ = self.device.Commit();
        }
    }
}

impl Layer {
    /// Place the layer at (x, y), clipped to w by h with rounded corners
    /// (`top` for the two top corners, `radius` for the bottom two).
    pub fn place(&self, x: f32, y: f32, w: f32, h: f32, top: f32, radius: f32) {
        unsafe {
            let _ = self.visual.SetOffsetX2(x);
            let _ = self.visual.SetOffsetY2(y);
            let c = &self.clip;
            let _ = c.SetLeft2(0.0);
            let _ = c.SetTop2(0.0);
            let _ = c.SetRight2(w);
            let _ = c.SetBottom2(h);
            for set in [
                IDCompositionRectangleClip::SetTopLeftRadiusX2,
                IDCompositionRectangleClip::SetTopLeftRadiusY2,
                IDCompositionRectangleClip::SetTopRightRadiusX2,
                IDCompositionRectangleClip::SetTopRightRadiusY2,
            ] {
                let _ = set(c, top);
            }
            for set in [
                IDCompositionRectangleClip::SetBottomLeftRadiusX2,
                IDCompositionRectangleClip::SetBottomLeftRadiusY2,
                IDCompositionRectangleClip::SetBottomRightRadiusX2,
                IDCompositionRectangleClip::SetBottomRightRadiusY2,
            ] {
                let _ = set(c, radius);
            }
        }
    }
}

/// Detach a view's visual from its layer.
pub(crate) fn detach(parent: &IDCompositionVisual2, child: &IDCompositionVisual2) {
    unsafe {
        let _ = parent.RemoveVisual(child);
    }
}
