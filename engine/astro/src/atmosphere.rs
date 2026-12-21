pub fn refraction_rad(true_altitude_rad: f64) -> f64 {
    let h = true_altitude_rad.to_degrees().max(-1.0);
    let arcmin = 1.02 / (h + 10.3 / (h + 5.11)).to_radians().tan() + 0.001_927_9;
    (arcmin / 60.0).to_radians()
}

pub fn airmass(apparent_altitude_rad: f64) -> f64 {
    let z = 90.0 - apparent_altitude_rad.to_degrees().max(0.0);
    1.0 / (z.to_radians().cos() + 0.505_72 * (96.079_95 - z).powf(-1.6364))
}
