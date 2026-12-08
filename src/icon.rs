// Hotwire's icon: a pink circle with a white lightning bolt. Used for the window (main.rs) and,
// through build.rs, for the icon of Hotwire.exe itself. Plain Rust, so build.rs can include! it.

/// The icon as RGBA pixels, `n` x `n`, drawn with 4x4 supersampling.
#[allow(dead_code)]
pub fn icon_rgba(n: usize) -> Vec<u8> {
    const PINK: (u8, u8, u8) = (240, 72, 150);
    let bolt: [(f32, f32); 7] = [(146.0, 34.0), (70.0, 142.0), (122.0, 142.0), (104.0, 222.0), (186.0, 108.0), (134.0, 108.0), (158.0, 34.0)];
    let inside = |x: f32, y: f32| {
        let mut c = false;
        let mut j = bolt.len() - 1;
        for i in 0..bolt.len() {
            let (xi, yi) = bolt[i];
            let (xj, yj) = bolt[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    let mut rgba = vec![0u8; n * n * 4];
    for py in 0..n {
        for px in 0..n {
            // In the 256-unit space the bolt is drawn in.
            let (mut circle, mut white) = (0u32, 0u32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let x = (px as f32 + (sx as f32 + 0.5) / 4.0) * 256.0 / n as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / 4.0) * 256.0 / n as f32;
                    if (x - 128.0).powi(2) + (y - 128.0).powi(2) <= 120.0f32.powi(2) {
                        circle += 1;
                        if inside(x, y) {
                            white += 1;
                        }
                    }
                }
            }
            let i = (py * n + px) * 4;
            let t = white as f32 / circle.max(1) as f32;
            let mix = |a: u8| (a as f32 * (1.0 - t) + 255.0 * t) as u8;
            rgba[i] = mix(PINK.0);
            rgba[i + 1] = mix(PINK.1);
            rgba[i + 2] = mix(PINK.2);
            rgba[i + 3] = (circle * 255 / 16) as u8;
        }
    }
    rgba
}
