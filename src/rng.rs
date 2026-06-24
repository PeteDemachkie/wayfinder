#[derive(Debug, Clone, Copy)]
pub(crate) struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    pub(crate) fn new(seed: u64) -> Self {
        Self { state: seed.max(1) }
    }

    pub(crate) fn next(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    pub(crate) fn range(&mut self, upper: u64) -> u64 {
        self.next() % upper
    }

    pub(crate) fn unit_f32(&mut self) -> f32 {
        const SCALE: f32 = 1.0 / ((1_u64 << 24) as f32);
        ((self.next() >> 40) as f32) * SCALE
    }
}
