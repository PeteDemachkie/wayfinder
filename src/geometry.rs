/// A stipple coordinate scaled into the 0.0..1.0 range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedPoint {
    /// Horizontal position as a fraction of image width.
    pub x: f32,
    /// Vertical position as a fraction of image height.
    pub y: f32,
}

impl NormalizedPoint {
    /// Convert a normalized stipple coordinate into an image pixel.
    pub fn to_pixel(self, width: u32, height: u32) -> PixelPoint {
        PixelPoint {
            x: normalized_to_pixel_axis(self.x, width),
            y: normalized_to_pixel_axis(self.y, height),
        }
    }

    pub(crate) fn distance_squared(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }
}

/// A concrete pixel coordinate for graphical output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PixelPoint {
    /// Horizontal pixel coordinate.
    pub x: u32,
    /// Vertical pixel coordinate.
    pub y: u32,
}

impl PixelPoint {
    /// Convert an image pixel into the standard normalized stipple format.
    pub fn to_normalized(self, width: u32, height: u32) -> NormalizedPoint {
        NormalizedPoint {
            x: (self.x as f32 + 0.5) / width as f32,
            y: (self.y as f32 + 0.5) / height as f32,
        }
    }

    /// Return each pixel on the straight line from this point to another.
    pub fn points_between(self, other: Self) -> Vec<Self> {
        let mut points = Vec::new();

        let dx = (other.x as i32 - self.x as i32).abs();
        let dy = (other.y as i32 - self.y as i32).abs();
        let sx = if self.x < other.x { 1 } else { -1 };
        let sy = if self.y < other.y { 1 } else { -1 };
        let mut err = dx - dy;

        let mut current = self;
        loop {
            points.push(current);
            if current == other {
                break;
            }
            let err2 = err * 2;
            if err2 > -dy {
                err -= dy;
                current.x = (current.x as i32 + sx) as u32;
            }
            if err2 < dx {
                err += dx;
                current.y = (current.y as i32 + sy) as u32;
            }
        }

        points
    }
}

fn normalized_to_pixel_axis(value: f32, length: u32) -> u32 {
    if length == 0 {
        return 0;
    }

    (value.clamp(0.0, 1.0) * length as f32)
        .floor()
        .min((length - 1) as f32) as u32
}
