//! Köppen–Geiger climate classes from monthly temperature and
//! precipitation, by the rules of Peel, Finlayson & McMahon (2007), "Updated
//! world map of the Köppen–Geiger climate classification" (the same rules
//! as Beck et al. 2018): the polar climates first (warmest month below
//! 10 °C), then the dry ones (annual precipitation below ten times a
//! threshold that rises with temperature and with how much of the rain
//! falls in summer), then by the coldest month tropical (18 °C or more),
//! temperate (above 0 °C) or cold; the second letter tells when the dry
//! season is, the third how warm the summer is. Summer is April to
//! September north of the equator, October to March south of it.

/// The 30 classes, in the order of their numbers.
pub const CODES: [&str; 30] = [
    "Af", "Am", "Aw", "BWh", "BWk", "BSh", "BSk", "Csa", "Csb", "Csc", "Cwa", "Cwb", "Cwc", "Cfa", "Cfb", "Cfc", "Dsa", "Dsb", "Dsc", "Dsd", "Dwa", "Dwb", "Dwc", "Dwd", "Dfa", "Dfb", "Dfc", "Dfd", "ET", "EF",
];

/// What each class is called.
pub const NAMES: [&str; 30] = [
    "热带雨林气候",
    "热带季风气候",
    "热带草原气候",
    "热沙漠气候",
    "冷沙漠气候",
    "热半干旱气候",
    "冷半干旱气候",
    "地中海气候（夏季炎热）",
    "地中海气候（夏季温暖）",
    "地中海气候（夏季凉爽）",
    "冬干亚热带气候（夏季炎热）",
    "冬干亚热带高原气候（夏季温暖）",
    "冬干亚热带高原气候（夏季凉爽）",
    "湿润亚热带气候",
    "温带海洋性气候",
    "亚寒带海洋性气候",
    "夏干大陆性气候（夏季炎热）",
    "夏干大陆性气候（夏季温暖）",
    "夏干亚寒带气候",
    "夏干亚寒带气候（冬季极寒）",
    "冬干大陆性气候（夏季炎热）",
    "冬干大陆性气候（夏季温暖）",
    "冬干亚寒带气候",
    "冬干亚寒带气候（冬季极寒）",
    "湿润大陆性气候（夏季炎热）",
    "湿润大陆性气候（夏季温暖）",
    "亚寒带针叶林气候",
    "亚寒带气候（冬季极寒）",
    "苔原气候",
    "冰原气候",
];

/// The usual colours of the classes on Köppen–Geiger maps (Beck et al.
/// 2018).
pub const COLOURS: [[u8; 3]; 30] = [
    [0, 0, 255],
    [0, 120, 255],
    [70, 170, 250],
    [255, 0, 0],
    [255, 150, 150],
    [245, 165, 0],
    [255, 220, 100],
    [255, 255, 0],
    [200, 200, 0],
    [150, 150, 0],
    [150, 255, 150],
    [100, 200, 100],
    [50, 150, 50],
    [200, 255, 80],
    [100, 255, 80],
    [50, 200, 0],
    [255, 0, 255],
    [200, 0, 200],
    [150, 50, 150],
    [150, 100, 150],
    [170, 175, 255],
    [90, 120, 220],
    [75, 80, 180],
    [50, 0, 135],
    [0, 255, 255],
    [55, 200, 255],
    [0, 125, 125],
    [0, 70, 95],
    [178, 178, 178],
    [102, 102, 102],
];

/// The number of a class by its code.
pub fn number(code: &str) -> Option<usize> {
    CODES.iter().position(|c| *c == code)
}

/// The class of a place from its twelve monthly mean temperatures (°C) and
/// precipitation totals (mm), January first, north of the equator or not.
pub fn classify(temp: &[f64; 12], rain: &[f64; 12], north: bool) -> usize {
    let mat = temp.iter().sum::<f64>() / 12.0;
    let map: f64 = rain.iter().sum();
    let hot = temp.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let cold = temp.iter().copied().fold(f64::INFINITY, f64::min);
    let warm_months = temp.iter().filter(|t| **t > 10.0).count();
    let dry = rain.iter().copied().fold(f64::INFINITY, f64::min);
    // the summer half: April–September in the north
    let summer = |m: usize| (3..9).contains(&m) == north;
    let (mut s_dry, mut s_wet, mut w_dry, mut w_wet, mut s_total) = (f64::INFINITY, 0.0_f64, f64::INFINITY, 0.0_f64, 0.0);
    for (m, p) in rain.iter().enumerate() {
        if summer(m) {
            s_dry = s_dry.min(*p);
            s_wet = s_wet.max(*p);
            s_total += p;
        } else {
            w_dry = w_dry.min(*p);
            w_wet = w_wet.max(*p);
        }
    }
    let code = |s: &str| number(s).expect("a class");
    if hot < 10.0 {
        return code(if hot > 0.0 { "ET" } else { "EF" });
    }
    // the dryness threshold (mm), higher when the rain falls in summer
    let threshold = if map > 0.0 && (map - s_total) >= 0.7 * map {
        2.0 * mat
    } else if map > 0.0 && s_total >= 0.7 * map {
        2.0 * mat + 28.0
    } else {
        2.0 * mat + 14.0
    };
    if map < 10.0 * threshold {
        let desert = map < 5.0 * threshold;
        let hot_dry = mat >= 18.0;
        return code(match (desert, hot_dry) {
            (true, true) => "BWh",
            (true, false) => "BWk",
            (false, true) => "BSh",
            (false, false) => "BSk",
        });
    }
    if cold >= 18.0 {
        return code(if dry >= 60.0 {
            "Af"
        } else if dry >= 100.0 - map / 25.0 {
            "Am"
        } else {
            "Aw"
        });
    }
    let season = if s_dry < 40.0 && s_dry < w_wet / 3.0 {
        's'
    } else if w_dry < s_wet / 10.0 {
        'w'
    } else {
        'f'
    };
    let group = if cold > 0.0 { 'C' } else { 'D' };
    let summer_heat = if hot >= 22.0 {
        'a'
    } else if warm_months >= 4 {
        'b'
    } else if group == 'D' && cold < -38.0 {
        'd'
    } else {
        'c'
    };
    code(&format!("{group}{season}{summer_heat}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(t: [f64; 12], p: [f64; 12], north: bool) -> &'static str {
        CODES[classify(&t, &p, north)]
    }

    /// Climate normals of a few well-known stations (monthly means, rounded)
    /// and the class they are given on Köppen–Geiger maps.
    #[test]
    fn known_stations_are_classed_as_on_the_maps() {
        // Singapore: Af
        assert_eq!(class([26.5, 27.1, 27.5, 27.9, 28.3, 28.3, 27.9, 27.9, 27.6, 27.6, 27.0, 26.4], [234., 115., 170., 154., 171., 130., 158., 175., 163., 193., 254., 318.], true), "Af");
        // Kolkata: Aw
        assert_eq!(class([19.4, 23.1, 27.9, 30.6, 31.0, 30.6, 29.4, 29.2, 29.2, 27.9, 24.1, 20.1], [11., 23., 32., 49., 133., 290., 400., 368., 324., 177., 34., 5.], true), "Aw");
        // Cairo: BWh
        assert_eq!(class([14.0, 15.1, 17.6, 21.4, 24.9, 27.4, 28.2, 28.1, 26.3, 23.5, 19.2, 15.4], [5., 4., 4., 1., 0., 0., 0., 0., 0., 1., 3., 6.], true), "BWh");
        // Rome: Csa
        assert_eq!(class([7.5, 8.3, 10.5, 13.4, 17.6, 21.7, 24.4, 24.5, 21.0, 16.6, 11.8, 8.6], [67., 73., 58., 81., 53., 34., 19., 37., 73., 113., 115., 81.], true), "Csa");
        // London: Cfb
        assert_eq!(class([5.2, 5.3, 7.6, 9.9, 13.3, 16.5, 18.7, 18.5, 15.7, 12.0, 8.0, 5.5], [55., 41., 42., 44., 49., 45., 45., 50., 49., 69., 59., 55.], true), "Cfb");
        // Hong Kong: Cwa
        assert_eq!(class([16.3, 16.8, 19.1, 22.6, 25.9, 27.9, 28.8, 28.6, 27.7, 25.5, 21.8, 17.9], [33., 35., 74., 137., 293., 492., 400., 403., 291., 87., 37., 26.], true), "Cwa");
        // Moscow: Dfb
        assert_eq!(class([-6.5, -6.7, -1.0, 6.7, 13.2, 17.0, 19.2, 17.0, 11.3, 5.6, -1.2, -5.2], [52., 41., 35., 37., 49., 80., 85., 82., 68., 71., 55., 52.], true), "Dfb");
        // Beijing: Dwa
        assert_eq!(class([-3.1, 0.3, 6.7, 14.8, 20.8, 24.9, 26.7, 25.5, 20.8, 13.7, 5.0, -0.9], [3., 5., 9., 26., 35., 78., 185., 160., 46., 22., 10., 3.], true), "Dwa");
        // Yakutsk: Dfd
        assert_eq!(class([-38.6, -33.8, -20.1, -4.8, 7.5, 16.4, 19.5, 15.2, 6.1, -7.8, -27.0, -37.6], [8., 6., 5., 7., 16., 31., 37., 38., 22., 16., 13., 9.], true), "Dfd");
        // Sydney, south of the equator: Cfa
        assert_eq!(class([23.5, 23.6, 22.4, 19.8, 16.8, 14.3, 13.4, 14.5, 17.1, 19.2, 20.8, 22.4], [91., 131., 117., 115., 98., 131., 70., 76., 64., 76., 84., 77.], false), "Cfa");
        // Perth, south of the equator: Csa
        assert_eq!(class([24.5, 24.9, 23.1, 19.8, 16.4, 14.0, 13.1, 13.5, 14.8, 17.0, 20.1, 22.6], [17., 13., 19., 36., 87., 125., 145., 125., 80., 54., 22., 10.], false), "Csa");
        // Barrow (Utqiaġvik): ET; Vostok: EF
        assert_eq!(class([-25.6, -27.5, -25.9, -17.6, -6.1, 1.9, 5.0, 3.6, -0.6, -9.2, -18.0, -23.6], [4., 4., 3., 4., 4., 9., 26., 28., 17., 11., 5., 4.], true), "ET");
        assert_eq!(class([-32.0, -44.3, -57.9, -64.7, -65.6, -65.2, -66.7, -67.0, -65.6, -57.3, -43.4, -32.0], [0.; 12], false), "EF");
    }

    #[test]
    fn the_codes_names_and_colours_agree() {
        assert_eq!(CODES.len(), NAMES.len());
        for (k, c) in CODES.iter().enumerate() {
            assert_eq!(number(c), Some(k));
        }
        let distinct: std::collections::HashSet<_> = COLOURS.iter().collect();
        assert_eq!(distinct.len(), COLOURS.len());
    }
}
