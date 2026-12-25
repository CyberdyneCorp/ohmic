//! A grid of braille dots, two wide and four high in every cell.

/// Dots per cell, across and down.
pub(crate) const DOTS: (usize, usize) = (2, 4);

/// The bit of each dot in the braille block, by row and column.
const BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// Dots drawn by traces. A cell takes the colour of the trace drawn last.
#[derive(Clone, Debug)]
pub(crate) struct Canvas {
    columns: usize,
    rows: usize,
    cells: Vec<(u8, usize)>,
}

impl Canvas {
    /// A blank canvas of `columns` by `rows` cells.
    pub(crate) fn new(columns: usize, rows: usize) -> Self {
        Self { columns, rows, cells: vec![(0, 0); columns * rows] }
    }

    /// Dots across.
    pub(crate) const fn width(&self) -> usize {
        self.columns * DOTS.0
    }

    /// Dots down.
    pub(crate) const fn height(&self) -> usize {
        self.rows * DOTS.1
    }

    /// The braille character of a cell and the trace that owns it, unless the
    /// cell is blank.
    pub(crate) fn cell(&self, column: usize, row: usize) -> Option<(char, usize)> {
        let (bits, owner) = *self.cells.get(row * self.columns + column)?;
        if bits == 0 {
            return None;
        }
        char::from_u32(0x2800 + u32::from(bits)).map(|symbol| (symbol, owner))
    }

    /// Lights one dot. The position must be on the canvas.
    fn dot(&mut self, x: usize, y: usize, owner: usize) {
        let cell = &mut self.cells[y / DOTS.1 * self.columns + x / DOTS.0];
        cell.0 |= BITS[y % DOTS.1][x % DOTS.0];
        cell.1 = owner;
    }

    /// Lights the dots of a column between two heights, clipped to the canvas.
    pub(crate) fn span(&mut self, x: i64, from: f64, to: f64, owner: usize) {
        let Some(x) = usize::try_from(x).ok().filter(|x| *x < self.width()) else {
            return;
        };
        let bottom = self.height() as f64 - 1.0;
        let (top, end) = (from.min(to).round(), from.max(to).round());
        if end < 0.0 || top > bottom {
            return;
        }
        for y in top.max(0.0) as usize..=end.min(bottom) as usize {
            self.dot(x, y, owner);
        }
    }

    /// Joins two points, clipped to the canvas. Points that are not finite
    /// have no place and draw nothing.
    pub(crate) fn line(&mut self, from: (f64, f64), to: (f64, f64), owner: usize) {
        let limits = (self.width() as f64 - 1.0, self.height() as f64 - 1.0);
        let Some((from, to)) = clip(from, to, limits) else {
            return;
        };
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0);
        for step in 0..=steps as u32 {
            let share = f64::from(step) / steps;
            let x = (from.0 + dx * share).round().clamp(0.0, limits.0);
            let y = (from.1 + dy * share).round().clamp(0.0, limits.1);
            self.dot(x as usize, y as usize, owner);
        }
    }
}

type Point = (f64, f64);

/// Cuts a line to the dots `0..=limits`, by the Liang-Barsky method. Half a
/// dot of margin keeps points that round onto the canvas.
fn clip(from: Point, to: Point, limits: Point) -> Option<(Point, Point)> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if !(dx.is_finite() && dy.is_finite()) {
        return None;
    }
    let (mut enter, mut leave) = (0.0f64, 1.0f64);
    for (delta, start, limit) in [(dx, from.0, limits.0), (dy, from.1, limits.1)] {
        for (speed, room) in [(-delta, start + 0.499), (delta, limit + 0.499 - start)] {
            if speed == 0.0 {
                if room < 0.0 {
                    return None;
                }
            } else if speed < 0.0 {
                enter = enter.max(room / speed);
            } else {
                leave = leave.min(room / speed);
            }
        }
    }
    (enter <= leave).then_some((
        (from.0 + dx * enter, from.1 + dy * enter),
        (from.0 + dx * leave, from.1 + dy * leave),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(canvas: &Canvas) -> Vec<String> {
        (0..canvas.rows)
            .map(|row| {
                (0..canvas.columns)
                    .map(|column| canvas.cell(column, row).map_or(' ', |cell| cell.0))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn every_dot_lands_on_its_own_bit() {
        let mut canvas = Canvas::new(1, 1);
        let mut seen = 0u8;
        for y in 0..4 {
            for x in 0..2 {
                let before = canvas.cells[0].0;
                canvas.dot(x, y, 3);
                seen |= canvas.cells[0].0 ^ before;
                assert_eq!((canvas.cells[0].0 ^ before).count_ones(), 1);
            }
        }
        assert_eq!(seen, 0xff);
        assert_eq!(canvas.cell(0, 0), Some(('⣿', 3)));
    }

    #[test]
    fn lines_are_clipped_not_dropped() {
        let mut canvas = Canvas::new(2, 1);
        canvas.line((-1e12, 0.0), (1e12, 0.0), 0);
        assert_eq!(text(&canvas), ["⠉⠉"]);
        let mut canvas = Canvas::new(2, 1);
        canvas.line((0.0, 10.0), (3.0, 10.0), 0);
        canvas.line((f64::NEG_INFINITY, 0.0), (3.0, 0.0), 0);
        canvas.line((0.0, f64::NAN), (3.0, 0.0), 0);
        assert_eq!(text(&canvas), ["  "]);
    }

    #[test]
    fn diagonals_have_no_holes() {
        let mut canvas = Canvas::new(2, 1);
        canvas.line((0.0, 3.0), (3.0, 0.0), 0);
        assert_eq!(text(&canvas), ["⡠⠊"]);
    }

    #[test]
    fn spans_clip_to_the_canvas() {
        let mut canvas = Canvas::new(1, 2);
        canvas.span(0, -50.0, 4.0, 0);
        canvas.span(1, 9.0, 20.0, 0);
        canvas.span(2, 0.0, 1.0, 0);
        canvas.span(-1, 0.0, 1.0, 0);
        assert_eq!(text(&canvas), ["⡇", "⠁"]);
    }
}
