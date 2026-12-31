//! Nearest point queries on a hashed grid.

use glam::Vec3;

use super::noise::hash;

pub struct Near<'a> {
    points: &'a [Vec3],
    cell: f32,
    mask: usize,
    /// Point indices by bucket. Hash collisions only cost time.
    start: Vec<u32>,
    sorted: Vec<u32>,
}

impl<'a> Near<'a> {
    /// `cell` works best near the usual distance between points.
    pub fn new(points: &'a [Vec3], cell: f32) -> Self {
        let mask = (points.len() * 2).next_power_of_two() - 1;
        let mut near = Self { points, cell: cell.max(1e-4), mask, start: vec![0; mask + 2], sorted: vec![0; points.len()] };
        let bucket: Vec<usize> = points.iter().map(|p| near.bucket(near.key(*p))).collect();
        bucket.iter().for_each(|b| near.start[b + 1] += 1);
        (0..=mask).for_each(|b| near.start[b + 1] += near.start[b]);
        let mut fill = near.start.clone();
        for (k, b) in bucket.into_iter().enumerate() {
            near.sorted[fill[b] as usize] = k as u32;
            fill[b] += 1;
        }
        near
    }

    fn key(&self, p: Vec3) -> [i32; 3] {
        (p / self.cell).floor().as_ivec3().to_array()
    }

    fn bucket(&self, c: [i32; 3]) -> usize {
        hash(c[0] as u32, c[1] as u32, c[2] as u32) as usize & self.mask
    }

    /// Index and squared distance of the closest accepted point within
    /// `limit`. The lower index wins a tie.
    pub fn closest(&self, p: Vec3, limit: f32, accept: impl Fn(usize) -> bool) -> Option<(usize, f32)> {
        let c = self.key(p);
        let mut best: Option<(usize, f32)> = None;
        for ring in 0..=(limit / self.cell).ceil() as i32 {
            // Nothing in this ring is closer than what was found.
            let reach = (ring - 1).max(0) as f32 * self.cell;
            if best.is_some_and(|(_, far)| far < reach * reach) {
                break;
            }
            for z in -ring..=ring {
                for y in -ring..=ring {
                    let shell = z.abs() == ring || y.abs() == ring;
                    for x in (-ring..=ring).step_by(if shell || ring == 0 { 1 } else { 2 * ring as usize }) {
                        let at = [c[0] + x, c[1] + y, c[2] + z];
                        let b = self.bucket(at);
                        for k in &self.sorted[self.start[b] as usize..self.start[b + 1] as usize] {
                            let k = *k as usize;
                            let far = self.points[k].distance_squared(p);
                            let closer = far <= limit * limit && best.is_none_or(|(j, d)| far < d || far == d && k < j);
                            if closer && self.key(self.points[k]) == at && accept(k) {
                                best = Some((k, far));
                            }
                        }
                    }
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::super::noise::unit;
    use super::*;

    #[test]
    fn finds_what_a_full_search_finds() {
        let point = |seed: u32, k: u32| Vec3::new(unit(seed, k, 0), unit(seed, k, 1), unit(seed, k, 2) * 0.1);
        let points: Vec<Vec3> = (0..700).map(|k| point(1, k)).collect();
        for cell in [0.01, 0.05, 0.4] {
            let near = Near::new(&points, cell);
            for (k, limit) in (0..200).map(|k| (k, [0.02, 0.1, 2.0][k as usize % 3])) {
                let p = point(2, k) * 1.2 - 0.1;
                let accept = |j: usize| !j.is_multiple_of(3);
                let full = (0..points.len())
                    .filter(|j| accept(*j) && points[*j].distance(p) <= limit)
                    .min_by(|a, b| points[*a].distance_squared(p).total_cmp(&points[*b].distance_squared(p)));
                assert_eq!(near.closest(p, limit, accept).map(|(j, _)| j), full, "cell {cell}, limit {limit}");
            }
        }
        assert!(Near::new(&[], 0.1).closest(Vec3::ZERO, 1.0, |_| true).is_none());
    }
}
