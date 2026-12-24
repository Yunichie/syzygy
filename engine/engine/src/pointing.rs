use astro::{dot, multiply};

const REVERSED_RAD: f64 = 179.9 * std::f64::consts::PI / 180.0;

pub(crate) fn view_from_phone(
    [x, y, z, w]: [f64; 4],
    quarter_turns: u8,
    declination_rad: f64,
) -> [[f64; 3]; 3] {
    let double = 2.0 / (x * x + y * y + z * z + w * w);
    let east = [
        1.0 - double * (y * y + z * z),
        double * (x * y - z * w),
        double * (x * z + y * w),
    ];
    let north = [
        double * (x * y + z * w),
        1.0 - double * (x * x + z * z),
        double * (y * z - x * w),
    ];
    let up = [
        double * (x * z - y * w),
        double * (y * z + x * w),
        1.0 - double * (x * x + y * y),
    ];
    let (sin, cos) = declination_rad.sin_cos();
    let phone = [0, 1, 2].map(|axis| {
        [
            north[axis] * cos - east[axis] * sin,
            -east[axis] * cos - north[axis] * sin,
            up[axis],
        ]
    });
    let [right, top, back] = phone;
    let opposite = |axis: [f64; 3]| axis.map(|value| -value);
    match quarter_turns % 4 {
        0 => [right, top, back],
        1 => [opposite(top), right, back],
        2 => [opposite(right), opposite(top), back],
        _ => [top, opposite(right), back],
    }
}

fn turn_between(from: &[[f64; 3]; 3], to: &[[f64; 3]; 3]) -> ([f64; 3], f64) {
    let turn = to.map(|row| from.map(|other| dot(row, other)));
    let twist = [
        turn[2][1] - turn[1][2],
        turn[0][2] - turn[2][0],
        turn[1][0] - turn[0][1],
    ];
    let trace = turn[0][0] + turn[1][1] + turn[2][2];
    (twist, dot(twist, twist).sqrt().atan2(trace - 1.0))
}

pub(crate) fn angle_between(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> f64 {
    turn_between(a, b).1
}

pub(crate) fn turn_towards(from: &[[f64; 3]; 3], to: &[[f64; 3]; 3], share: f64) -> [[f64; 3]; 3] {
    let (twist, angle_rad) = turn_between(from, to);
    let length = dot(twist, twist).sqrt();
    if length <= 0.0 || angle_rad > REVERSED_RAD {
        return *to;
    }
    let [x, y, z] = twist.map(|value| value / length);
    let (sin, cos) = (share * angle_rad).sin_cos();
    let rest = 1.0 - cos;
    let turn = [
        [
            cos + rest * x * x,
            rest * x * y - sin * z,
            rest * x * z + sin * y,
        ],
        [
            rest * x * y + sin * z,
            cos + rest * y * y,
            rest * y * z - sin * x,
        ],
        [
            rest * x * z - sin * y,
            rest * y * z + sin * x,
            cos + rest * z * z,
        ],
    ];
    multiply(turn, *from)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_1_SQRT_2 as S, PI, TAU};

    use super::*;
    use crate::camera::{angles_from_view, view_from_horizontal};
    use crate::sky::tests::largest_difference;

    fn assert_angles(quaternion: [f64; 4], turns: u8, declination_deg: f64, expected: [f64; 3]) {
        let view = view_from_phone(quaternion, turns, declination_deg.to_radians());
        for (actual, expected) in angles_from_view(&view).into_iter().zip(expected) {
            let off = (actual - expected.to_radians() + PI).rem_euclid(TAU) - PI;
            assert!(
                off.abs() <= 1e-9,
                "{quaternion:?} {turns}: {actual} {expected}"
            );
        }
    }

    #[test]
    fn phone_orientations_map_to_the_sky() {
        for (quaternion, turns, expected) in [
            ([S, 0.0, 0.0, S], 0, [0.0, 0.0, 0.0]),
            ([0.5, -0.5, -0.5, 0.5], 0, [90.0, 0.0, 0.0]),
            ([0.0, 0.0, 0.0, 1.0], 0, [0.0, -90.0, 0.0]),
            ([S, 0.0, 0.0, S], 1, [0.0, 0.0, -90.0]),
            ([S, 0.0, 0.0, S], 2, [0.0, 0.0, 180.0]),
            ([S, 0.0, 0.0, S], 3, [0.0, 0.0, 90.0]),
            ([0.5, -0.5, 0.5, 0.5], 1, [0.0, 0.0, 0.0]),
            ([0.5, 0.5, -0.5, 0.5], 3, [0.0, 0.0, 0.0]),
        ] {
            assert_angles(quaternion, turns, 0.0, expected);
        }
        let overhead = view_from_phone([1.0, 0.0, 0.0, 0.0], 0, 0.0);
        assert!((angles_from_view(&overhead)[1] - PI / 2.0).abs() <= 1e-9);
    }

    #[test]
    fn declination_moves_magnetic_north_east() {
        for declination_deg in [10.0, -10.0] {
            let expected = [declination_deg, 0.0, 0.0];
            assert_angles([S, 0.0, 0.0, S], 0, declination_deg, expected);
        }
    }

    #[test]
    fn turning_by_shares() {
        for step in 0..10 {
            let step = f64::from(step);
            let from = view_from_horizontal(step, 0.15 * step - 0.7, 0.3 * step);
            let to = view_from_horizontal(1.2 * step + 0.1, 0.7 - 0.1 * step, -0.2 * step);
            let angle_rad = angle_between(&from, &to);
            assert!(largest_difference(&turn_towards(&from, &to, 0.0), &from) <= 1e-9);
            assert!(largest_difference(&turn_towards(&from, &to, 1.0), &to) <= 1e-9);
            let half = turn_towards(&from, &to, 0.5);
            assert!((angle_between(&half, &to) - angle_rad / 2.0).abs() <= 1e-9);
            let product = half.map(|row| half.map(|other| dot(row, other)));
            for (axis, row) in product.into_iter().enumerate() {
                for (other, value) in row.into_iter().enumerate() {
                    let expected = if axis == other { 1.0 } else { 0.0 };
                    assert!((value - expected).abs() <= 1e-9, "{half:?}");
                }
            }
        }
    }
}
