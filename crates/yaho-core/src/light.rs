//! Tells lit pictures from dark ones.

/// Lit pictures are at least this much brighter than the dark ones around them.
const STEP: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lit,
    Dark,
}

/// Judges each picture by its neighbours, so a dropped picture or slowly changing
/// room light does not confuse it.
pub fn kinds(brightness: &[f32]) -> Vec<Option<Kind>> {
    (0..brightness.len())
        .map(|i| {
            let here = brightness[i];
            let before = i.checked_sub(1).map(|j| here - brightness[j]);
            let after = brightness.get(i + 1).map(|b| here - b);
            let mut steps = before.into_iter().chain(after).filter(|d| d.abs() >= STEP);
            let first = steps.next()?;
            // brighter than one neighbour and darker than the other: no blinking light
            if steps.any(|d| (d > 0.0) != (first > 0.0)) {
                return None;
            }
            Some(if first > 0.0 { Kind::Lit } else { Kind::Dark })
        })
        .collect()
}

#[derive(Debug)]
pub struct Summary {
    pub lit: f32,
    pub dark: f32,
    /// Share of neighbouring pictures that switch between lit and dark.
    pub blinking: f32,
}

pub fn summary(brightness: &[f32]) -> Summary {
    let kinds = kinds(brightness);
    let mean = |k: Kind| {
        let v: Vec<f32> = brightness.iter().zip(&kinds).filter(|(_, x)| **x == Some(k)).map(|(b, _)| *b).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let switches = kinds.windows(2).filter(|w| w[0].is_some() && w[1].is_some() && w[0] != w[1]).count();
    Summary {
        lit: mean(Kind::Lit),
        dark: mean(Kind::Dark),
        blinking: switches as f32 / kinds.len().saturating_sub(1).max(1) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blinking_light_is_seen_even_with_a_dropped_picture() {
        let s = summary(&[40.0, 10.0, 41.0, 11.0, 42.0, 43.0, 12.0, 44.0, 12.0]);
        assert!(s.blinking > 0.8, "{s:?}");
        assert!(s.lit > 39.0 && s.dark < 13.0, "{s:?}");
    }

    #[test]
    fn steady_or_slowly_changing_light_is_not_blinking() {
        assert_eq!(summary(&[30.0; 10]).blinking, 0.0);
        let ramp: Vec<f32> = (0..10).map(|i| i as f32 * 6.0).collect();
        assert!(summary(&ramp).blinking < 0.2);
        assert_eq!(summary(&[]).blinking, 0.0);
    }
}
