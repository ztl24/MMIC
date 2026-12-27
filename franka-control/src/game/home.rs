//! Session-relative return. A segment ends only after the shared smoother
//! and the measured pose have both settled. No commands go to the hand.
use super::{MAX_VERTICAL_SPEED_M_S, feel::HORIZONTAL_LIMIT_M_S};
use serde::Serialize;

pub(super) const TOLERANCE_M: f64 = 0.001;
// Split the 3D error budget between planar and vertical errors.
const SEGMENT_TOLERANCE_M: f64 = TOLERANCE_M * std::f64::consts::FRAC_1_SQRT_2;
const GAIN_PER_S: f64 = 1.25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum HomeStage {
    #[default]
    Idle,
    Raising,
    Horizontal,
    Lowering,
    Arrived,
    Cancelled,
}

impl HomeStage {
    /// A positive relative Z means we are already above the home plane.
    /// Select the next leg from measurements, never from the command integral.
    pub fn at_rest([x, y, z]: [f64; 3]) -> Self {
        let planar = x.hypot(y);
        if planar.hypot(z) <= TOLERANCE_M {
            Self::Arrived
        } else if z < -SEGMENT_TOLERANCE_M {
            Self::Raising
        } else if planar > SEGMENT_TOLERANCE_M {
            Self::Horizontal
        } else {
            Self::Lowering
        }
    }

    pub fn target(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Horizontal => {
                let distance = x.hypot(y);
                if distance > SEGMENT_TOLERANCE_M {
                    let k = GAIN_PER_S.min(HORIZONTAL_LIMIT_M_S / distance);
                    return [-x * k, -y * k, 0.];
                }
            }
            Self::Raising | Self::Lowering if z.abs() > SEGMENT_TOLERANCE_M => {
                let v = (-z * GAIN_PER_S).clamp(-MAX_VERTICAL_SPEED_M_S, MAX_VERTICAL_SPEED_M_S);
                return [0., 0., v];
            }
            _ => {}
        }
        [0.; 3]
    }
}
