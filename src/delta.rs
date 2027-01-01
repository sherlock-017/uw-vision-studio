//! Coordinate-aligned differences for maps and water volumes. The direction
//! is always reference -> current, matching the synchronized video view.
use crate::analysis::{Report, Settings, Surface};
use bevy_math::{Vec3, vec3};

pub(crate) const SURFACES: [Surface; 6] = [
    Surface::Near,
    Surface::Horizontal,
    Surface::Longitudinal,
    Surface::Wall,
    Surface::Sphere,
    Surface::Floor,
];
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Measure {
    Seen,
    Overlap,
    Lit,
    Both,
}
impl Measure {
    pub const ALL: [Self; 4] = [Self::Seen, Self::Overlap, Self::Lit, Self::Both];
    pub fn pass(self, n: u8) -> bool {
        match self {
            Self::Seen => n & 3 != 0,
            Self::Overlap => n & 3 >= 2,
            Self::Lit => n & 8 != 0,
            Self::Both => n & 3 != 0 && n & 8 != 0,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Change {
    Gain,
    Loss,
    Kept,
    Miss,
    Excluded,
}
impl Change {
    pub fn of(pair: [u8; 2], measure: Measure) -> Self {
        if pair.iter().any(|n| n & 7 > 3) {
            return Self::Excluded;
        }
        match pair.map(|n| measure.pass(n)) {
            [false, true] => Self::Gain,
            [true, false] => Self::Loss,
            [true, true] => Self::Kept,
            [false, false] => Self::Miss,
        }
    }
}
#[derive(Clone, Default, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Tally {
    pub gains: usize,
    pub losses: usize,
    pub kept: usize,
    pub missed: usize,
    /// Occupied by equipment in just one of the plans.
    pub distinct: usize,
}
impl Tally {
    fn record(&mut self, pair: [u8; 2], m: Measure) {
        match Change::of(pair, m) {
            Change::Gain => self.gains += 1,
            Change::Loss => self.losses += 1,
            Change::Kept => self.kept += 1,
            Change::Miss => self.missed += 1,
            Change::Excluded => {
                self.distinct += usize::from((pair[0] & 7 > 3) != (pair[1] & 7 > 3))
            }
        }
    }
    pub fn total(self) -> usize {
        self.gains + self.losses + self.kept + self.missed
    }
}

pub(crate) struct Field<'a> {
    pub surface: Surface,
    pub measure: Measure,
    pub size: Vec3,
    pub settings: Settings,
    pub reps: [&'a Report; 2],
    pub dims: [usize; 3],
    pub data: [&'a [u8]; 2],
}
impl<'a> Field<'a> {
    pub fn new(
        reps: [&'a Report; 2],
        surface: Surface,
        measure: Measure,
        size: Vec3,
        settings: Settings,
    ) -> Self {
        let (dims, data) = if surface == Surface::Near {
            let [left, right] = reps.map(|r| &r.volume);
            debug_assert_eq!(left.grid, right.grid);
            (
                left.grid.dims,
                [left.cells.as_slice(), right.cells.as_slice()],
            )
        } else {
            let maps = reps.map(|r| &r.maps[crate::analysis_ui::map_index(surface)]);
            debug_assert_eq!(maps[0].surface, maps[1].surface);
            ([maps[0].w, maps[0].h, 1], maps.map(|m| m.pixels.as_slice()))
        };
        Self {
            surface,
            measure,
            size,
            settings,
            reps,
            dims,
            data,
        }
    }
    pub fn area(&self) -> usize {
        self.dims[0] * self.dims[1]
    }
    pub fn shape(&self) -> [usize; 2] {
        [self.dims[0], self.dims[1]]
    }
    pub fn pair(&self, i: usize) -> [u8; 2] {
        self.data.map(|d| d[i])
    }
    pub fn change(&self, i: usize) -> Change {
        Change::of(self.pair(i), self.measure)
    }
    pub fn point(&self, i: usize) -> Vec3 {
        if self.surface == Surface::Near {
            return self.reps[0].volume.grid.point(i);
        }
        let [nx, ny] = self.shape();
        self.surface.point(
            (i % nx) as f32 / (nx - 1) as f32,
            (i / nx) as f32 / (ny - 1) as f32,
            &self.settings,
            self.size,
        )
    }
    pub fn aspect(&self) -> f32 {
        if self.surface == Surface::Near {
            let len = self.size + Vec3::splat(self.settings.outer * 2.);
            return len.x / len.y;
        }
        if self.surface.cut() {
            let d = self.point(0) - self.point(self.area() - 1);
            return d.x.abs() / d.y.abs().max(d.z.abs()).max(1e-6);
        }
        2.
    }
    pub fn nearest_z(&self, z: f32) -> usize {
        if self.surface != Surface::Near {
            return 0;
        }
        let g = self.reps[0].volume.grid;
        (g.index(vec3(g.start.x, g.start.y, z.clamp(g.start.z, -g.start.z))) / self.area())
            .min(g.dims[2] - 1)
    }
    pub fn layer(&self, k: usize) -> std::ops::Range<usize> {
        k * self.area()..(k + 1) * self.area()
    }
}

#[derive(Default)]
pub(crate) struct Distribution {
    pub total: Tally,
    pub layers: Vec<Tally>,
}
impl Distribution {
    pub fn compute(f: &Field<'_>) -> Self {
        let mut total = Tally::default();
        let mut layers = vec![Tally::default(); f.dims[2]];
        for (z, layer) in layers.iter_mut().enumerate() {
            for i in f.layer(z) {
                let pair = f.pair(i);
                total.record(pair, f.measure);
                layer.record(pair, f.measure);
            }
        }
        Self { total, layers }
    }
    /// Find a changed area, not an arbitrary corner pixel. Prefer a populous
    /// layer, then the interior of the largest connected region in that plane.
    pub fn representative(&self, f: &Field<'_>, which: Change, preferred: usize) -> Option<usize> {
        let count = |v: &Tally| match which {
            Change::Gain => v.gains,
            Change::Loss => v.losses,
            Change::Kept => v.kept,
            Change::Miss => v.missed,
            Change::Excluded => 0,
        };
        let (z, _) = self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, v)| count(v) > 0)
            .max_by_key(|(i, v)| (count(v), std::cmp::Reverse(i.abs_diff(preferred))))?;
        let [w, h] = f.shape();
        let mut mask = f.layer(z).map(|i| f.change(i) == which).collect::<Vec<_>>();
        let i = region_center(&mut mask, w, h)?;
        Some(i + z * f.area())
    }
}

fn region_center(mask: &mut [bool], w: usize, h: usize) -> Option<usize> {
    let mut best = None;
    let mut biggest = 0;
    let mut area = vec![];
    for i in 0..mask.len() {
        if !mask[i] {
            continue;
        }
        area.clear();
        area.push(i);
        mask[i] = false;
        let mut k = 0;
        let (mut sx, mut sy) = (0., 0.);
        while k < area.len() {
            let cell = area[k];
            let x = cell % w;
            let y = cell / w;
            sx += x as f64;
            sy += y as f64;
            let mut visit = |j: usize| {
                if mask[j] {
                    mask[j] = false;
                    area.push(j);
                }
            };
            if x > 0 {
                visit(cell - 1);
            }
            if x + 1 < w {
                visit(cell + 1);
            }
            if y > 0 {
                visit(cell - w);
            }
            if y + 1 < h {
                visit(cell + w);
            }
            k += 1;
        }
        if k > biggest {
            biggest = k;
            let dist = |i: usize| {
                (sx / k as f64 - (i % w) as f64).powi(2) + (sy / k as f64 - (i / w) as f64).powi(2)
            };
            best = area
                .iter()
                .copied()
                .min_by(|&a, &b| dist(a).total_cmp(&dist(b)));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignore_equipment_and_reverse_direction() {
        for m in Measure::ALL {
            for i in [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11] {
                for j in [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11] {
                    let mut a = Tally::default();
                    let mut b = Tally::default();
                    a.record([i, j], m);
                    b.record([j, i], m);
                    assert_eq!(a.total(), usize::from(i & 7 < 4 && j & 7 < 4));
                    assert_eq!(a.gains, b.losses);
                    assert_eq!(a.kept, b.kept);
                    assert_eq!(a.distinct, b.distinct);
                }
            }
        }
        assert_eq!(Change::of([1, 10], Measure::Seen), Change::Kept);
        assert_eq!(Change::of([1, 10], Measure::Overlap), Change::Gain);
        assert_eq!(Change::of([1, 10], Measure::Both), Change::Gain);
        assert_eq!(Change::of([10, 0], Measure::Lit), Change::Loss);
        assert_eq!(Change::of([4, 1], Measure::Seen), Change::Excluded);
    }
    #[test]
    fn region_is_contiguous_and_cell_belongs_to_it() {
        let mut mask = [
            true, false, false, false, true, true, true, false, true, true, true, false, true,
            true, true, false,
        ];
        assert_eq!(region_center(&mut mask[4..], 4, 3), Some(5));
        assert_eq!(region_center(&mut [false, false], 1, 2), None);
        assert_eq!(region_center(&mut [true, false], 1, 2), Some(0));
        assert_eq!(
            region_center(&mut [false, true, true, false], 2, 2),
            Some(1)
        );
    }
}
