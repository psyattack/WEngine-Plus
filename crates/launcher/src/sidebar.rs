//! Launcher sidebar sizing.
//!
//! The sidebar is resized by dragging its right edge. Widths are kept in rem units so the panel
//! follows the launcher's text scale; the pointer position is converted by the view. With no
//! saved preference the expanded width fits the widest localized tab label; once the user drags
//! below that fitted minimum, the sidebar snaps to a compact icon rail. Expanding again has a
//! slightly higher threshold, which prevents flicker while the pointer rests near the boundary.

use gpui_kit::{px, rems, FontWeight, TextRun, Window};

use crate::app::Page;
use crate::i18n::{t, Lang};

/// Fallback expanded width when no label measurement is available (15 rem / 240 px at a 16 px rem).
pub(crate) const DEFAULT_WIDTH_REMS: f32 = 15.0;
/// Expanded widths are quantized to 1/8 rem (2 px at the default 16 px rem).
pub(crate) const WIDTH_QUANTUM_REMS: f32 = 0.125;
/// Largest expanded width; keeps a useful content area at the minimum window size.
pub(crate) const MAX_WIDTH_REMS: f32 = 20.0;
/// Compact rail width: enough for the icons and their selected/hover pill.
pub(crate) const COLLAPSED_WIDTH_REMS: f32 = 4.5;
/// Dragging more than this below the fitted minimum collapses the sidebar to the icon rail.
pub(crate) const COLLAPSE_OVERSHOOT_REMS: f32 = 1.0;
/// While collapsed, dragging this far past the fitted minimum brings the labels back. The gap
/// between the collapse and expand thresholds is intentional hysteresis.
pub(crate) const EXPAND_OVERSHOOT_REMS: f32 = 0.5;

/// Sidebar outer horizontal padding on each side (1.25 rem).
pub(crate) const SIDEBAR_PADDING_REMS: f32 = 1.25;
/// Horizontal padding inside each expanded navigation item on each side (0.75 rem).
pub(crate) const NAV_PADDING_REMS: f32 = 0.75;
/// Gap between a tab icon and its label (0.5 rem).
pub(crate) const NAV_GAP_REMS: f32 = 0.5;
/// Navigation labels use `text_sm` (0.875 rem); the active one is semibold.
pub(crate) const NAV_LABEL_FONT_SIZE_REMS: f32 = 0.875;
/// A sub-pixel guard so shaped glyph advances never round outside the available label width.
const FIT_SAFETY_REMS: f32 = 0.0625;

/// Marker carried by GPUI's active drag while the sidebar resize handle is held. The launcher's
/// root listens for drag moves carrying this type and converts the pointer position into a width.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SidebarResizeDrag;

/// Computes the smallest expanded sidebar width that fits every currently visible tab label.
///
/// Labels are shaped with the window's UI font at `text_sm` size in semibold (the active tab's
/// weight, and the widest weight), using the same glyph measurement as painting. The result is
/// rounded up to [`WIDTH_QUANTUM_REMS`] with a one-pixel safety guard so ascenders/kerning cannot
/// clip the longest label.
pub(crate) fn measure_sidebar_fit_rems(window: &Window, lang: Lang) -> f32 {
    let rem_size = window.rem_size();
    if rem_size <= px(0.0) {
        return DEFAULT_WIDTH_REMS;
    }
    let rem_size_f = rem_size.as_f32();
    let base_style = window.text_style();
    let icon_rems = base_style.font_size.to_pixels(rem_size).as_f32() / rem_size_f;
    let label_font_size = rems(NAV_LABEL_FONT_SIZE_REMS).to_pixels(rem_size);
    let mut font = base_style.font();
    font.weight = FontWeight::SEMIBOLD;
    let mut widest_label = px(0.0);
    for page in Page::ALL {
        let label = t(lang, page.nav_key());
        let run = TextRun {
            len: label.len(),
            font: font.clone(),
            color: base_style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            label.to_string().into(),
            label_font_size,
            &[run],
            None,
        );
        widest_label = widest_label.max(line.width());
    }
    fitted_sidebar_width_rems(widest_label.as_f32() / rem_size_f, icon_rems)
}

/// Pure part of [`measure_sidebar_fit_rems`] for unit tests.
pub(crate) fn fitted_sidebar_width_rems(widest_label_rems: f32, icon_rems: f32) -> f32 {
    let non_label =
        2.0 * SIDEBAR_PADDING_REMS + 2.0 * NAV_PADDING_REMS + NAV_GAP_REMS + icon_rems.max(0.0);
    let raw = non_label + widest_label_rems.max(0.0) + FIT_SAFETY_REMS;
    let stepped = (raw / WIDTH_QUANTUM_REMS).ceil() * WIDTH_QUANTUM_REMS;
    stepped.clamp(COLLAPSED_WIDTH_REMS + WIDTH_QUANTUM_REMS, MAX_WIDTH_REMS)
}

fn quantize_nearest(value: f32) -> f32 {
    (value / WIDTH_QUANTUM_REMS).round() * WIDTH_QUANTUM_REMS
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SidebarState {
    /// Preferred expanded width in rem. `None` means fit the widest current tab label.
    expanded_width_rems: Option<f32>,
    collapsed: bool,
}

impl SidebarState {
    /// Restores the persisted preference. Invalid widths fall back to the fitted default.
    pub(crate) fn from_preference(width_rems: Option<f32>, collapsed: bool) -> Self {
        let expanded_width_rems = width_rems
            .filter(|width| width.is_finite() && *width > 0.0)
            .map(|width| width.clamp(COLLAPSED_WIDTH_REMS, MAX_WIDTH_REMS));
        Self {
            expanded_width_rems,
            collapsed,
        }
    }

    pub(crate) fn explicit_width_rems(&self) -> Option<f32> {
        self.expanded_width_rems
    }

    pub(crate) fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    /// Width to render for the current fitted minimum. Saved widths never shrink below the
    /// fitted label width, so switching to a longer translation cannot clip its labels.
    pub(crate) fn effective_width_rems(&self, fit_width_rems: f32) -> f32 {
        if self.collapsed {
            return COLLAPSED_WIDTH_REMS;
        }
        let fit = normalized_fit(fit_width_rems);
        match self.expanded_width_rems {
            Some(width) => quantize_nearest(width.max(fit)).clamp(fit, MAX_WIDTH_REMS),
            None => fit,
        }
    }

    /// Updates the sidebar for a resize drag. `requested_width_rems` is the preferred expanded
    /// width after removing the pointer's grab offset from its window-relative position.
    /// Returns whether the visible or persisted state changed.
    pub(crate) fn drag_to(&mut self, requested_width_rems: f32, fit_width_rems: f32) -> bool {
        if !requested_width_rems.is_finite() || !fit_width_rems.is_finite() || fit_width_rems <= 0.0
        {
            return false;
        }
        let fit = normalized_fit(fit_width_rems);
        if self.collapsed {
            if requested_width_rems <= fit + EXPAND_OVERSHOOT_REMS {
                return false;
            }
            let width = quantize_nearest(requested_width_rems).clamp(fit, MAX_WIDTH_REMS);
            self.collapsed = false;
            self.expanded_width_rems = Some(width);
            true
        } else if requested_width_rems < fit - COLLAPSE_OVERSHOOT_REMS {
            self.collapsed = true;
            true
        } else {
            let width = quantize_nearest(requested_width_rems).clamp(fit, MAX_WIDTH_REMS);
            if self.expanded_width_rems.is_none() && width <= fit {
                // Still in the fitted default or its short overshoot slack: preserve automatic
                // fitting instead of freezing the current language's minimum as a custom width.
                return false;
            }
            let changed = self.expanded_width_rems != Some(width);
            if changed {
                self.expanded_width_rems = Some(width);
            }
            changed
        }
    }

    /// Double-click on the handle toggles between the compact rail and the last expanded width
    /// (or the fitted default when no explicit width was chosen).
    pub(crate) fn toggle_collapsed(&mut self) -> bool {
        self.collapsed = !self.collapsed;
        true
    }
}

fn normalized_fit(fit_width_rems: f32) -> f32 {
    if fit_width_rems.is_finite() && fit_width_rems > 0.0 {
        fit_width_rems.clamp(COLLAPSED_WIDTH_REMS + WIDTH_QUANTUM_REMS, MAX_WIDTH_REMS)
    } else {
        DEFAULT_WIDTH_REMS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIT: f32 = 11.0;

    #[test]
    fn fitted_width_is_the_padding_icon_and_widest_label_rounded_up() {
        // 2.5rem sidebar padding + 1.5rem nav padding + 0.5rem gap + 1rem icon + 6rem label.
        let expected_raw = 2.5 + 1.5 + 0.5 + 1.0 + 6.0 + FIT_SAFETY_REMS;
        let expected = (expected_raw / WIDTH_QUANTUM_REMS).ceil() * WIDTH_QUANTUM_REMS;
        let width = fitted_sidebar_width_rems(6.0, 1.0);
        assert_eq!(width, expected);
        assert!(width < 12.0);
        // Never below the rail plus a usable expanded width, never above the maximum.
        assert_eq!(fitted_sidebar_width_rems(0.0, 0.0), 4.625);
        assert_eq!(fitted_sidebar_width_rems(40.0, 1.0), MAX_WIDTH_REMS);
    }

    #[test]
    fn default_state_fits_its_labels_and_follows_the_measured_width() {
        let state = SidebarState::default();
        assert!(!state.is_collapsed());
        assert_eq!(state.explicit_width_rems(), None);
        assert_eq!(state.effective_width_rems(FIT), 11.0);
        assert_eq!(state.effective_width_rems(12.5), 12.5);
    }

    #[test]
    fn dragging_expanded_range_quantizes_clamps_and_backfills_longer_labels() {
        let mut state = SidebarState::default();
        assert!(state.drag_to(17.53, FIT));
        assert_eq!(state.effective_width_rems(FIT), 17.5);
        assert_eq!(state.explicit_width_rems(), Some(17.5));
        assert!(!state.drag_to(17.5, FIT));

        assert!(state.drag_to(30.0, FIT));
        assert_eq!(state.effective_width_rems(FIT), MAX_WIDTH_REMS);
        assert!(!state.is_collapsed());

        // A wider saved preference is kept. A longer translation raises the fitted minimum, and
        // that minimum still wins over a saved preference that is now too narrow, without
        // overwriting the saved preference for when the shorter language returns.
        assert_eq!(state.effective_width_rems(18.0), MAX_WIDTH_REMS);
        let saved = SidebarState::from_preference(Some(17.5), false);
        assert_eq!(saved.effective_width_rems(18.0), 18.0);
        assert_eq!(saved.explicit_width_rems(), Some(17.5));
        assert_eq!(state.explicit_width_rems(), Some(MAX_WIDTH_REMS));
    }

    #[test]
    fn fitted_default_survives_small_left_slack_but_strong_shrinking_collapses() {
        let mut state = SidebarState::default();
        assert!(!state.drag_to(FIT - 0.5, FIT));
        assert_eq!(state.explicit_width_rems(), None);
        assert!(!state.is_collapsed());
        assert_eq!(state.effective_width_rems(FIT), FIT);

        assert!(state.drag_to(FIT - COLLAPSE_OVERSHOOT_REMS - 0.01, FIT));
        assert!(state.is_collapsed());
        assert_eq!(state.effective_width_rems(FIT), COLLAPSED_WIDTH_REMS);
        assert_eq!(state.explicit_width_rems(), None);
    }

    #[test]
    fn custom_width_shrinks_to_fit_then_collapses_and_restores_its_last_width() {
        let mut state = SidebarState::default();
        state.drag_to(17.0, FIT);
        assert!(state.drag_to(12.0, FIT));
        assert_eq!(state.effective_width_rems(FIT), 12.0);
        assert!(state.drag_to(11.05, FIT));
        assert_eq!(state.effective_width_rems(FIT), 11.0);

        assert!(!state.drag_to(FIT - 0.5, FIT));
        assert!(!state.is_collapsed());
        assert!(state.drag_to(FIT - COLLAPSE_OVERSHOOT_REMS - 0.01, FIT));
        assert!(state.is_collapsed());
        assert!(state.toggle_collapsed());
        assert!(!state.is_collapsed());
        assert_eq!(state.effective_width_rems(FIT), 11.0);
    }

    #[test]
    fn collapsed_rail_needs_expand_hysteresis_and_tracks_the_pointer() {
        let mut state = SidebarState::default();
        state.drag_to(FIT - COLLAPSE_OVERSHOOT_REMS - 0.01, FIT);
        assert!(state.is_collapsed());

        assert!(!state.drag_to(FIT + 0.2, FIT));
        assert!(!state.drag_to(FIT + EXPAND_OVERSHOOT_REMS, FIT));
        assert!(state.is_collapsed());
        assert_eq!(state.effective_width_rems(FIT), COLLAPSED_WIDTH_REMS);

        assert!(state.drag_to(FIT + EXPAND_OVERSHOOT_REMS + 0.01, FIT));
        assert!(!state.is_collapsed());
        assert_eq!(state.explicit_width_rems(), Some(11.5));
        assert_eq!(state.effective_width_rems(FIT), 11.5);

        // Reverse jitter in the hysteresis band keeps the labels visible.
        state.drag_to(FIT - 0.5, FIT);
        assert!(!state.is_collapsed());
        assert_eq!(state.effective_width_rems(FIT), FIT);
    }

    #[test]
    fn double_click_toggles_and_restores_custom_or_fitted_width() {
        let mut fitted = SidebarState::default();
        assert!(fitted.toggle_collapsed());
        assert!(fitted.is_collapsed());
        assert_eq!(fitted.effective_width_rems(FIT), COLLAPSED_WIDTH_REMS);
        assert!(fitted.toggle_collapsed());
        assert_eq!(fitted.effective_width_rems(FIT), FIT);

        let mut custom = SidebarState::default();
        custom.drag_to(17.0, FIT);
        assert!(custom.toggle_collapsed());
        assert!(custom.is_collapsed());
        assert!(custom.toggle_collapsed());
        assert_eq!(custom.effective_width_rems(FIT), 17.0);
    }

    #[test]
    fn persisted_preferences_restore_and_invalid_values_fall_back_to_fit() {
        let custom = SidebarState::from_preference(Some(16.5), false);
        assert_eq!(custom.effective_width_rems(FIT), 16.5);
        let collapsed = SidebarState::from_preference(Some(16.5), true);
        assert!(collapsed.is_collapsed());
        assert_eq!(collapsed.explicit_width_rems(), Some(16.5));
        assert_eq!(
            SidebarState::from_preference(None, true).effective_width_rems(FIT),
            COLLAPSED_WIDTH_REMS
        );

        for invalid in [Some(f32::NAN), Some(f32::INFINITY), Some(0.0), Some(-2.0)] {
            let state = SidebarState::from_preference(invalid, false);
            assert_eq!(state.explicit_width_rems(), None);
            assert_eq!(state.effective_width_rems(FIT), FIT);
        }
        assert_eq!(
            SidebarState::from_preference(Some(100.0), false).explicit_width_rems(),
            Some(MAX_WIDTH_REMS)
        );
    }

    #[test]
    fn non_finite_positions_and_minima_are_ignored() {
        let mut state = SidebarState::default();
        assert!(!state.drag_to(f32::NAN, FIT));
        assert!(!state.drag_to(f32::INFINITY, FIT));
        assert!(!state.drag_to(12.0, f32::NAN));
        assert!(!state.drag_to(12.0, 0.0));
        assert_eq!(state, SidebarState::default());
    }
}
