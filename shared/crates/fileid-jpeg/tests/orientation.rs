//! `decode_oriented` against the upright decode turned afterwards, pixel for pixel, for every fixture, scale and
//! orientation.

mod common;

use common::*;
use fileid_jpeg::{Orientation, decode, decode_oriented};

const ORIENTATIONS: [Orientation; 8] = [
    Orientation::Upright,
    Orientation::FlipHorizontal,
    Orientation::Rotate180,
    Orientation::FlipVertical,
    Orientation::Rotate90FlipH,
    Orientation::Rotate90,
    Orientation::Rotate270FlipH,
    Orientation::Rotate270,
];

struct Frame {
    w: usize,
    h: usize,
    c: usize,
    px: Vec<u8>,
}

impl Frame {
    fn at(&self, x: usize, y: usize) -> &[u8] {
        &self.px[(y * self.w + x) * self.c..][..self.c]
    }

    fn map(&self, w: usize, h: usize, from: impl Fn(usize, usize) -> (usize, usize)) -> Frame {
        let mut px = Vec::with_capacity(self.px.len());
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = from(x, y);
                px.extend_from_slice(self.at(sx, sy));
            }
        }
        Frame { w, h, c: self.c, px }
    }

    fn flip_h(&self) -> Frame {
        self.map(self.w, self.h, |x, y| (self.w - 1 - x, y))
    }

    fn flip_v(&self) -> Frame {
        self.map(self.w, self.h, |x, y| (x, self.h - 1 - y))
    }

    /// The same turns as `fileid_image::Image::rotate`: a clockwise turn moves (x, y) to (h - 1 - y, x).
    fn rotate(&self, clockwise: bool) -> Frame {
        if clockwise {
            self.map(self.h, self.w, |x, y| (y, self.h - 1 - x))
        } else {
            self.map(self.h, self.w, |x, y| (self.w - 1 - y, x))
        }
    }

    /// `fileid_image::Image::oriented`, step for step.
    fn oriented(&self, o: Orientation) -> Frame {
        match o {
            Orientation::Upright => self.map(self.w, self.h, |x, y| (x, y)),
            Orientation::FlipHorizontal => self.flip_h(),
            Orientation::FlipVertical => self.flip_v(),
            Orientation::Rotate180 => self.flip_h().flip_v(),
            Orientation::Rotate90 => self.rotate(true),
            Orientation::Rotate270 => self.rotate(false),
            Orientation::Rotate90FlipH => self.rotate(true).flip_h(),
            Orientation::Rotate270FlipH => self.rotate(false).flip_h(),
        }
    }
}

#[test]
fn every_orientation_matches_the_upright_decode_turned_afterwards() {
    let mut checked = 0;
    // The repository's photographs are wide enough to be placed in tiles; the fixtures are placed a row at a time.
    for (name, data) in fixtures().into_iter().chain(repo_jpegs()) {
        for scale in SCALES {
            let Ok(upright) = decode(&data, scale, &limits()) else {
                continue;
            };
            let frame = Frame {
                w: upright.width as usize,
                h: upright.height as usize,
                c: upright.format.channels(),
                px: upright.pixels,
            };
            for o in ORIENTATIONS {
                let got = decode_oriented(&data, scale, &limits(), o).unwrap();
                let want = frame.oriented(o);
                assert_eq!(
                    (got.width as usize, got.height as usize),
                    (want.w, want.h),
                    "{name} {scale:?} {o:?}"
                );
                assert_eq!(got.format, upright.format, "{name} {scale:?} {o:?}");
                assert!(got.pixels == want.px, "{name} {scale:?} {o:?}: pixels differ");
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "only {checked} decodes checked");
}
