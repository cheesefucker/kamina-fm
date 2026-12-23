use iced::{Point, Rectangle, Size};

pub const PAD: f32 = 10.0;

/// Places the items of the grid or list, so only visible ones have to be built.
#[derive(Debug, Clone, Copy)]
pub struct Geometry {
    pub cols: usize,
    pub cell: Size,
    pub count: usize,
    pub view: Size,
    pub list: bool,
}

impl Geometry {
    pub fn grid(view: Size, icon: f32, label: f32, line: f32, count: usize) -> Self {
        let want = (icon + 46.0).max(label);
        let space = (view.width - 2.0 * PAD).max(want);
        let cols = (space / want).floor().max(1.0) as usize;
        let cell = Size::new(space / cols as f32, icon + 2.0 * line + 30.0);
        Self { cols, cell, count, view, list: false }
    }

    pub fn list(view: Size, row: f32, count: usize) -> Self {
        let cell = Size::new((view.width - 2.0 * PAD).max(50.0), row);
        Self { cols: 1, cell, count, view, list: true }
    }

    fn top(&self) -> f32 {
        if self.list { 4.0 } else { 10.0 }
    }

    pub fn rows(&self) -> usize {
        self.count.div_ceil(self.cols)
    }

    pub fn height(&self) -> f32 {
        self.rows() as f32 * self.cell.height + 2.0 * self.top() + 44.0
    }

    pub fn max_scroll(&self) -> f32 {
        (self.height() - self.view.height).max(0.0)
    }

    /// Visible rows with one row of margin on both sides.
    pub fn visible_rows(&self, scroll: f32) -> std::ops::Range<usize> {
        let first = ((scroll - self.top()) / self.cell.height).floor().max(1.0) as usize - 1;
        let shown = (self.view.height / self.cell.height).ceil() as usize + 3;
        let end = (first + shown).min(self.rows());
        first.min(end)..end
    }

    pub fn visible(&self, scroll: f32) -> std::ops::Range<usize> {
        let rows = self.visible_rows(scroll);
        rows.start * self.cols..(rows.end * self.cols).min(self.count)
    }

    pub fn row_top(&self, row: usize) -> f32 {
        self.top() + row as f32 * self.cell.height
    }

    /// The clickable area of an item in content coordinates.
    pub fn rect(&self, index: usize) -> Rectangle {
        let gap = if self.list { 0.0 } else { 3.0 };
        Rectangle {
            x: PAD + (index % self.cols) as f32 * self.cell.width + gap,
            y: self.row_top(index / self.cols) + gap,
            width: self.cell.width - 2.0 * gap,
            height: self.cell.height - 2.0 * gap,
        }
    }

    pub fn at(&self, point: Point) -> Option<usize> {
        let (x, y) = (point.x - PAD, point.y - self.top());
        if x < 0.0 || y < 0.0 || x >= self.cell.width * self.cols as f32 {
            return None;
        }
        let col = ((x / self.cell.width) as usize).min(self.cols - 1);
        let index = (y / self.cell.height) as usize * self.cols + col;
        (index < self.count && self.rect(index).contains(point)).then_some(index)
    }

    pub fn within(&self, band: Rectangle) -> Vec<usize> {
        let first = ((band.y - self.top()) / self.cell.height).floor().max(0.0) as usize;
        let last = ((band.y + band.height - self.top()) / self.cell.height).floor().max(0.0) as usize;
        let range = first * self.cols..((last + 1) * self.cols).min(self.count);
        range.filter(|i| self.rect(*i).intersects(&band)).collect()
    }

    /// The scroll offset that keeps the first visible item where it was in another layout.
    pub fn same_place(&self, old: &Self, scroll: f32) -> f32 {
        let same = old.cols == self.cols && old.cell.height == self.cell.height;
        if same || scroll <= old.top() || old.count != self.count {
            return scroll.min(self.max_scroll());
        }
        let row = (scroll - old.top()) / old.cell.height;
        let first = row as usize * old.cols;
        (self.row_top(first / self.cols) + row.fract() * self.cell.height).clamp(0.0, self.max_scroll())
    }

    /// The scroll offset that makes an item fully visible.
    pub fn reveal(&self, index: usize, scroll: f32) -> f32 {
        let rect = self.rect(index);
        let margin = 8.0;
        let low = rect.y + rect.height + margin - self.view.height;
        let high = rect.y - margin;
        let target = if high < scroll {
            high
        } else if low > scroll {
            low
        } else {
            scroll
        };
        target.clamp(0.0, self.max_scroll())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_survive_a_turn() {
        let wide = Geometry::grid(Size::new(1200.0, 600.0), 72.0, 112.0, 18.0, 1003);
        let tall = Geometry::grid(Size::new(700.0, 1100.0), 72.0, 112.0, 18.0, 1003);
        assert_ne!(wide.cols, tall.cols);
        let scroll = wide.row_top(20);
        let first = 20 * wide.cols;
        assert!(tall.visible(tall.same_place(&wide, scroll)).contains(&first));
        assert_eq!(wide.same_place(&wide, scroll), scroll);
        assert_eq!(tall.same_place(&wide, 0.0), 0.0);
        assert!(tall.same_place(&wide, wide.max_scroll()) <= tall.max_scroll());
    }

    #[test]
    fn hit_testing_matches_layout() {
        for geo in [
            Geometry::grid(Size::new(870.0, 600.0), 72.0, 112.0, 18.0, 1003),
            Geometry::list(Size::new(870.0, 600.0), 36.0, 1003),
        ] {
            for index in [0, 1, 7, 500, 1002] {
                assert_eq!(geo.at(geo.rect(index).center()), Some(index));
                let scroll = geo.reveal(index, 0.0);
                assert!(geo.visible(scroll).contains(&index));
                assert_eq!(geo.reveal(index, scroll), scroll);
            }
            assert_eq!(geo.at(Point::new(50.0, geo.height())), None);
            assert_eq!(geo.within(Rectangle::new(Point::ORIGIN, Size::new(900.0, geo.height()))).len(), 1003);
            assert!(geo.visible(geo.max_scroll()).contains(&1002));
        }
        let empty = Geometry::grid(Size::new(10.0, 10.0), 72.0, 112.0, 18.0, 0);
        assert_eq!(empty.visible(0.0), 0..0);
        assert_eq!(empty.at(Point::new(20.0, 20.0)), None);
    }
}
