use std::time::{Duration, Instant};

/// Transient feedback overlays (issue #104): drawn above the status line,
/// gone after LIFETIME_MS so they never fight the recomputed status text.
pub const LIFETIME: Duration = Duration::from_millis(2000);
pub const MAX_STACK: usize = 3;

pub struct Toast {
    pub text: String,
    pub expires: Instant,
}

/// Append (or refresh an identical text already on screen). Newest last;
/// the oldest is dropped past MAX_STACK.
pub fn push(toasts: &mut Vec<Toast>, text: String, now: Instant) {
    if let Some(pos) = toasts.iter().position(|t| t.text == text) {
        let t = toasts.remove(pos);
        toasts.push(Toast {
            expires: now + LIFETIME,
            ..t
        });
        return;
    }
    if toasts.len() >= MAX_STACK {
        toasts.remove(0);
    }
    toasts.push(Toast {
        text,
        expires: now + LIFETIME,
    });
}

/// Drop expired toasts; called from the main loop like search_pump.
pub fn pump(toasts: &mut Vec<Toast>, now: Instant) {
    toasts.retain(|t| t.expires > now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_keeps_toast_until_lifetime_expires() {
        let t0 = Instant::now();
        let mut toasts = Vec::new();
        push(&mut toasts, "saved".into(), t0);
        pump(&mut toasts, t0 + Duration::from_millis(1900));
        assert_eq!(toasts.len(), 1, "toast still inside its lifetime");
        pump(&mut toasts, t0 + Duration::from_millis(2100));
        assert!(toasts.is_empty(), "toast expired past its lifetime");
    }

    #[test]
    fn push_same_text_refreshes_instead_of_duplicating() {
        let t0 = Instant::now();
        let mut toasts = Vec::new();
        push(&mut toasts, "saved".into(), t0);
        push(&mut toasts, "saved".into(), t0 + Duration::from_millis(1500));
        assert_eq!(toasts.len(), 1);
        pump(&mut toasts, t0 + Duration::from_millis(2100));
        assert_eq!(toasts.len(), 1, "refresh extended the lifetime");
        pump(&mut toasts, t0 + Duration::from_millis(3600));
        assert!(toasts.is_empty());
    }

    #[test]
    fn push_caps_stack_dropping_oldest() {
        let t0 = Instant::now();
        let mut toasts = Vec::new();
        for i in 0..4 {
            push(&mut toasts, format!("t{i}"), t0);
        }
        assert_eq!(toasts.len(), MAX_STACK);
        assert_eq!(toasts[0].text, "t1", "oldest dropped");
        assert_eq!(toasts[MAX_STACK - 1].text, "t3");
    }
}
