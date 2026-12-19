//! CPyMO feedback policy, shared by every native output adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feedback {
    Confirm,
    Cancel,
    Move,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HapticDevice {
    Mobile,
    DesktopController,
}

impl Feedback {
    pub fn from_kind(kind: u8) -> Self {
        match kind {
            0 => Self::Confirm,
            1 => Self::Cancel,
            3 => Self::Hold,
            _ => Self::Move,
        }
    }

    pub fn sound_kind(self) -> u8 {
        match self {
            Self::Confirm | Self::Hold => 0,
            Self::Cancel => 1,
            Self::Move => 2,
        }
    }

    pub fn activation(self) -> bool {
        matches!(self, Self::Confirm | Self::Hold)
    }

    pub fn milliseconds(self, device: HapticDevice) -> u32 {
        match (device, self) {
            (HapticDevice::Mobile, Self::Cancel) => 50,
            (HapticDevice::Mobile, Self::Hold) => 20,
            (HapticDevice::Mobile, _) => 10,
            (HapticDevice::DesktopController, Self::Cancel) => 150,
            (HapticDevice::DesktopController, _) => 60,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessibility_feedback_matches_approved_cpymo_device_profiles() {
        use Feedback::*;
        let feedback = [Confirm, Cancel, Move, Hold];
        assert_eq!(
            feedback.map(|event| event.milliseconds(HapticDevice::Mobile)),
            [10, 50, 10, 20]
        );
        assert_eq!(
            feedback.map(|event| event.milliseconds(HapticDevice::DesktopController)),
            [60, 150, 60, 60]
        );
        assert_eq!(feedback.map(Feedback::sound_kind), [0, 1, 2, 0]);
        assert_eq!(
            feedback.map(Feedback::activation),
            [true, false, false, true]
        );
    }
}
