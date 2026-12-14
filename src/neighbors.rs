//! Buffered, directed lists. Each Rayon job owns its force outputs and its
//! contiguous segment of the adjacency table. No scatter writes or locks.
use glam::DVec3;
use rayon::prelude::*;

pub const BLOCK: usize = 512;

#[derive(Default)]
pub struct Block {
    offsets: Vec<usize>,
    ids: Vec<u32>,
}
impl Block {
    pub fn row(&self, i: usize) -> &[u32] {
        &self.ids[self.offsets[i]..self.offsets[i + 1]]
    }
}

#[derive(Default)]
pub struct List {
    pub blocks: Vec<Block>,
    reference: Vec<DVec3>,
    grid: Cells,
    key: Option<(f64, f64, bool)>,
    pub rebuilds: usize,
}

#[inline]
pub fn image(d: DVec3, half: f64, periodic: bool) -> DVec3 {
    if !periodic {
        return d;
    }
    let wrap = |x: f64| {
        if x > half {
            x - 2. * half
        } else if x < -half {
            x + 2. * half
        } else {
            x
        }
    };
    DVec3::new(wrap(d.x), wrap(d.y), wrap(d.z))
}

#[derive(Default)]
struct Cells {
    heads: Vec<u32>,
    next: Vec<u32>,
    side: usize,
    half: f64,
}
const END: u32 = u32::MAX;
impl Cells {
    fn coord(&self, x: DVec3) -> [usize; 3] {
        ((x + self.half) * (0.5 * self.side as f64 / self.half))
            .to_array()
            .map(|v| (v as usize).min(self.side - 1))
    }
    fn index(&self, [i, j, k]: [usize; 3]) -> usize {
        i + self.side * (j + self.side * k)
    }
    fn build(&mut self, x: &[DVec3], half: f64, r: f64) {
        // Reducing the grid resolution for sparse boxes only adds candidates.
        self.side = ((2. * half / r).floor() as usize)
            .clamp(1, (2. * x.len() as f64).cbrt().ceil().max(1.) as usize);
        self.half = half;
        self.heads.resize(self.side.pow(3), END);
        self.heads.fill(END);
        self.next.resize(x.len(), END);
        for (i, &p) in x.iter().enumerate() {
            let c = self.index(self.coord(p));
            self.next[i] = self.heads[c];
            self.heads[c] = i as u32;
        }
    }
    fn adjacent(&self, i: usize, periodic: bool) -> std::ops::Range<usize> {
        let n = self.side;
        if periodic && n > 2 {
            i + n - 1..i + n + 2
        } else {
            i.saturating_sub(1)..(i + 2).min(n)
        }
    }
    fn gather(&self, block: &mut Block, start: usize, x: &[DVec3], r2: f64, periodic: bool) {
        block.ids.clear();
        block.offsets.clear();
        block.offsets.push(0);
        for i in start..(start + BLOCK).min(x.len()) {
            let [a, b, c] = self.coord(x[i]);
            let n = self.side;
            for k in self.adjacent(c, periodic) {
                for j in self.adjacent(b, periodic) {
                    for h in self.adjacent(a, periodic) {
                        let mut p = self.heads[self.index([h % n, j % n, k % n])];
                        while p != END {
                            let q = p as usize;
                            if q != i
                                && image(x[i] - x[q], self.half, periodic).length_squared() <= r2
                            {
                                block.ids.push(p)
                            }
                            p = self.next[q];
                        }
                    }
                }
            }
            block.offsets.push(block.ids.len());
        }
    }
}

impl List {
    pub fn invalidate(&mut self) {
        self.key = None;
    }
    pub fn ensure(&mut self, x: &[DVec3], half: f64, periodic: bool, r: f64) {
        let skin = 0.25 * r;
        let key = Some((half, r, periodic));
        if self.key == key
            && x.len() == self.reference.len()
            && x.iter()
                .zip(&self.reference)
                .all(|(&p, &q)| image(p - q, half, periodic).length_squared() < 0.25 * skin * skin)
        {
            return;
        }
        self.grid.build(x, half, r + skin);
        self.blocks
            .resize_with(x.len().div_ceil(BLOCK), Block::default);
        let fill = |(b, block): (usize, &mut Block)| {
            self.grid
                .gather(block, b * BLOCK, x, (r + skin).powi(2), periodic)
        };
        if x.len() >= 4096 {
            self.blocks.par_iter_mut().enumerate().for_each(fill)
        } else {
            self.blocks.iter_mut().enumerate().for_each(fill)
        }
        self.reference.clear();
        self.reference.extend_from_slice(x);
        self.key = key;
        self.rebuilds += 1;
    }
}
