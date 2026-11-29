/// Engine version, shown on the About screen and in bug reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

use render::PointInstance;

const BLUE_WHITE: [f32; 3] = [0.75, 0.85, 1.0];
const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
const ORANGE: [f32; 3] = [1.0, 0.7, 0.45];

/// `count` points spread evenly over the whole sphere, with a few large dots among many small
/// ones, in three colours. The same `count` always gives the same points.
///
/// Placeholder content for the first prototype, used only until the star pack replaces it.
pub fn test_pattern(count: usize) -> Vec<PointInstance> {
    let golden_angle_rad = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    (0..count)
        .map(|index| {
            let z = 1.0 - 2.0 * (index as f32 + 0.5) / count as f32;
            let radius = (1.0 - z * z).sqrt();
            let longitude_rad = index as f32 * golden_angle_rad;
            PointInstance {
                direction: [
                    radius * longitude_rad.cos(),
                    radius * longitude_rad.sin(),
                    z,
                ],
                size_dp: match index {
                    index if index % 50 == 0 => 6.0,
                    index if index % 10 == 0 => 3.5,
                    _ => 2.0,
                },
                color_linear: [BLUE_WHITE, WHITE, ORANGE][index % 3],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pattern_is_unit_length_deterministic_and_even() {
        let points = test_pattern(1000);
        assert_eq!(points.len(), 1000);
        for point in &points {
            let [x, y, z] = point.direction;
            assert!((x * x + y * y + z * z - 1.0).abs() < 1e-6, "{point:?}");
        }
        assert_eq!(points, test_pattern(1000));
        assert_eq!(
            points
                .iter()
                .filter(|point| point.direction[2] < 0.0)
                .count(),
            500
        );
    }
}
