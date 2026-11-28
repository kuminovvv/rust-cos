//! Native desktop geometry inspired by Apple HIG / WWDC25 and WWDC26.
//! Values are our own Windows design tokens, not Apple platform constants.
pub const SPACE: f32 = 4.0;
pub const GUTTER: f32 = 16.0;
pub const WORKSPACE_RADIUS: u8 = 20;
pub const WORKSPACE_MARGIN: i8 = 6;
pub const DIALOG_RADIUS: u8 = 24;
pub const DIALOG_INSET: i8 = 16;
pub const CONTROL_RADIUS: u8 = 8;
pub const CONTROL_SIZE: f32 = 32.0;
pub const ROW_HEIGHT: f32 = 32.0;
pub const COMPOSER_RADIUS: u8 = 24;
pub const COMPOSER_INSET: i8 = 8;
pub const BUBBLE_RADIUS: u8 = 20;
pub const INSPECTOR_WIDTH: f32 = 240.0;

pub const fn nested_radius(parent: u8, inset: u8, minimum: u8) -> u8 {
    let radius = parent.saturating_sub(inset);
    if radius < minimum {
        minimum
    } else {
        radius
    }
}

pub fn conversation_width(available: f32, inspector: bool) -> (f32, bool) {
    // Keep the inspector out of the chat column at *every* window width.
    let show = inspector && available >= 920.0;
    let column = if show {
        available - INSPECTOR_WIDTH - GUTTER
    } else {
        available
    };
    ((column - GUTTER * 2.0).clamp(1.0, 704.0), show)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concentric_geometry() {
        assert_eq!(nested_radius(COMPOSER_RADIUS, COMPOSER_INSET as u8, 4), 16);
        assert_eq!(
            nested_radius(DIALOG_RADIUS, DIALOG_INSET as u8, 4),
            CONTROL_RADIUS
        );
        assert_eq!(nested_radius(8, 16, 4), 4);
    }
    #[test]
    fn responsive_column_never_overlaps_inspector() {
        for available in [320.0, 480.0, 919.0, 920.0, 998.0, 1180.0, 1440.0, 2200.0] {
            let (width, show) = conversation_width(available, true);
            assert!(
                width + GUTTER * 2.0 + if show { INSPECTOR_WIDTH + GUTTER } else { 0.0 }
                    <= available
            );
            assert!(width <= 704.0);
            assert_eq!(show, available >= 920.0);
        }
    }
}
