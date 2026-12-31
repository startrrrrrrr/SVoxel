//! Native GDI back buffer used for both WM_PAINT and print/QA captures.
use crate::render::Image;
use std::{cell::RefCell, collections::HashMap, mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Area(pub i32, pub i32, pub i32, pub i32);
impl Area {
    pub fn has(self, x: i32, y: i32) -> bool {
        x >= self.0 && y >= self.1 && x < self.0 + self.2 && y < self.1 + self.3
    }
    fn rect(self) -> RECT {
        RECT {
            left: self.0,
            top: self.1,
            right: self.0 + self.2,
            bottom: self.1 + self.3,
        }
    }
}
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn bgr(c: u32) -> u32 {
    (c & 0xff00) | ((c >> 16) & 255) | ((c & 255) << 16)
}
fn info(w: i32, h: i32) -> BITMAPINFO {
    let mut b: BITMAPINFO = Default::default();
    b.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    b.bmiHeader.biWidth = w;
    b.bmiHeader.biHeight = -h;
    b.bmiHeader.biPlanes = 1;
    b.bmiHeader.biBitCount = 32;
    b.bmiHeader.biCompression = BI_RGB;
    b
}
pub struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    fonts: RefCell<HashMap<(i32, bool), HFONT>>,
    pub w: i32,
    pub h: i32,
    #[cfg(test)]
    bits: *mut std::ffi::c_void,
}
impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bitmap =
                CreateDIBSection(dc, &info(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Self {
                dc,
                bitmap,
                old,
                w,
                h,
                fonts: RefCell::new(HashMap::new()),
                #[cfg(test)]
                bits,
            })
        }
    }
    pub fn blit(&self, dst: HDC) {
        unsafe {
            BitBlt(dst, 0, 0, self.w, self.h, self.dc, 0, 0, SRCCOPY);
        }
    }
    pub fn image(&self, x: i32, y: i32, img: &Image) {
        let (w, h) = (img.w as i32, img.h as i32);
        unsafe {
            StretchDIBits(
                self.dc,
                x,
                y,
                w,
                h,
                0,
                0,
                w,
                h,
                img.pixels.as_ptr().cast(),
                &info(w, h),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
    pub fn fill(&self, a: Area, c: u32) {
        unsafe {
            SetDCBrushColor(self.dc, bgr(c));
            FillRect(self.dc, &a.rect(), GetStockObject(DC_BRUSH));
        }
    }
    fn shape(&self, c: u32, stroke: u32, f: impl FnOnce(HDC)) {
        unsafe {
            let old = SelectObject(self.dc, GetStockObject(DC_BRUSH));
            let pen = SelectObject(self.dc, GetStockObject(DC_PEN));
            SetDCPenColor(self.dc, bgr(stroke));
            SetDCBrushColor(self.dc, bgr(c));
            f(self.dc);
            SelectObject(self.dc, pen);
            SelectObject(self.dc, old);
        }
    }
    pub fn panel(&self, Area(x, y, w, h): Area, r: i32, c: u32, stroke: u32) {
        self.shape(c, stroke, |d| unsafe {
            RoundRect(d, x, y, x + w, y + h, r * 2, r * 2);
        });
    }
    pub fn line(&self, (x, y): (i32, i32), (u, v): (i32, i32), color: u32) {
        self.shape(color, color, |d| unsafe {
            MoveToEx(d, x, y, null_mut());
            LineTo(d, u, v);
        });
    }
    pub fn poly(&self, p: &[(i32, i32)], color: u32) {
        let list = p.iter().map(|&(x, y)| POINT { x, y }).collect::<Vec<_>>();
        self.shape(color, color, |d| unsafe {
            Polygon(d, list.as_ptr(), list.len() as i32);
        });
    }
    pub fn text(&self, a: Area, s: &str, size: i32, bold: bool, c: u32, align: u32) {
        unsafe {
            let font = *self
                .fonts
                .borrow_mut()
                .entry((size, bold))
                .or_insert_with(|| {
                    CreateFontW(
                        -size,
                        0,
                        0,
                        0,
                        if bold { 600 } else { 400 },
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        0,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        wide("Microsoft YaHei UI").as_ptr(),
                    )
                });
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, bgr(c));
            let s = wide(s);
            DrawTextW(
                self.dc,
                s.as_ptr(),
                -1,
                &mut a.rect(),
                DT_NOPREFIX | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | align,
            );
            SelectObject(self.dc, old);
        }
    }
    pub fn cube(&self, x: i32, y: i32, r: i32, cs: [u32; 3]) {
        let d = r / 2;
        self.poly(&[(x - r, y - d), (x, y - r), (x + r, y - d), (x, y)], cs[0]);
        self.poly(&[(x - r, y - d), (x, y), (x, y + r), (x - r, y + d)], cs[1]);
        self.poly(&[(x, y), (x + r, y - d), (x + r, y + d), (x, y + r)], cs[2]);
    }
    #[cfg(test)]
    pub fn save(&self, path: &std::path::Path) {
        unsafe {
            GdiFlush();
        }
        let raw = unsafe {
            std::slice::from_raw_parts(self.bits as *const u8, (self.w * self.h * 4) as usize)
        };
        let rgb = raw
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect::<Vec<_>>();
        let mut png = png::Encoder::new(
            std::fs::File::create(path).unwrap(),
            self.w as u32,
            self.h as u32,
        );
        png.set_color(png::ColorType::Rgb);
        png.write_header().unwrap().write_image_data(&rgb).unwrap();
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
            for &font in self.fonts.get_mut().values() {
                DeleteObject(font);
            }
        }
    }
}
