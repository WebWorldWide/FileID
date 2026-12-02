//! 2D affine matrices in PDF's row-vector convention: `[x y 1] * M`.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix(pub [f64; 6]);

impl Matrix {
    pub const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn translate(tx: f64, ty: f64) -> Self {
        Matrix([1.0, 0.0, 0.0, 1.0, tx, ty])
    }

    /// Applies `self` first, then `next`.
    pub fn then(self, next: Matrix) -> Matrix {
        let [a1, b1, c1, d1, e1, f1] = self.0;
        let [a2, b2, c2, d2, e2, f2] = next.0;
        Matrix([
            a1 * a2 + b1 * c2,
            a1 * b2 + b1 * d2,
            c1 * a2 + d1 * c2,
            c1 * b2 + d1 * d2,
            e1 * a2 + f1 * c2 + e2,
            e1 * b2 + f1 * d2 + f2,
        ])
    }

    pub fn apply(self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (x * a + y * c + e, x * b + y * d + f)
    }

    pub fn from_operands(values: &[f64]) -> Option<Matrix> {
        let six: [f64; 6] = values.get(..6)?.try_into().ok()?;
        six.iter().all(|v| v.is_finite()).then_some(Matrix(six))
    }

    /// Quarter turns of the x axis image, counter-clockwise: 0 right, 1 up, 2 left, 3 down.
    pub fn direction(self) -> u8 {
        let [a, b, ..] = self.0;
        if a.abs() >= b.abs() {
            if a >= 0.0 { 0 } else { 2 }
        } else if b >= 0.0 {
            1
        } else {
            3
        }
    }

    pub fn y_scale(self) -> f64 {
        let [_, _, c, d, ..] = self.0;
        c.hypot(d)
    }
}

/// Maps user space to upright display space for a page's `/Rotate` (clockwise degrees).
pub fn page_matrix(media_box: [f64; 4], rotate: i32) -> Matrix {
    let [x0, y0, x1, y1] = media_box;
    match rotate {
        90 => Matrix([0.0, -1.0, 1.0, 0.0, -y0, x1]),
        180 => Matrix([-1.0, 0.0, 0.0, -1.0, x1, y1]),
        270 => Matrix([0.0, 1.0, -1.0, 0.0, y1, -x0]),
        _ => Matrix::translate(-x0, -y0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composition_applies_left_operand_first() {
        let m = Matrix::translate(10.0, 0.0).then(Matrix([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]));
        assert_eq!(m.apply(1.0, 1.0), (22.0, 2.0));
    }

    #[test]
    fn rotation_ninety_moves_top_left_to_top_right() {
        let m = page_matrix([0.0, 0.0, 100.0, 200.0], 90);
        assert_eq!(m.apply(0.0, 200.0), (200.0, 100.0));
        assert_eq!(m.apply(0.0, 0.0), (0.0, 100.0));
    }

    #[test]
    fn rotation_two_seventy_and_one_eighty() {
        let m = page_matrix([0.0, 0.0, 100.0, 200.0], 270);
        assert_eq!(m.apply(0.0, 0.0), (200.0, 0.0));
        assert_eq!(m.apply(100.0, 0.0), (200.0, 100.0));
        let m = page_matrix([0.0, 0.0, 100.0, 200.0], 180);
        assert_eq!(m.apply(0.0, 0.0), (100.0, 200.0));
    }

    #[test]
    fn directions_are_quantised() {
        assert_eq!(Matrix::IDENTITY.direction(), 0);
        assert_eq!(Matrix([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]).direction(), 1);
        assert_eq!(Matrix([-1.0, 0.0, 0.0, -1.0, 0.0, 0.0]).direction(), 2);
        assert_eq!(Matrix([0.0, -1.0, 1.0, 0.0, 0.0, 0.0]).direction(), 3);
    }

    #[test]
    fn operand_conversion_rejects_short_or_non_finite() {
        assert!(Matrix::from_operands(&[1.0, 0.0]).is_none());
        assert!(Matrix::from_operands(&[1.0, 0.0, 0.0, 1.0, f64::NAN, 0.0]).is_none());
    }
}
