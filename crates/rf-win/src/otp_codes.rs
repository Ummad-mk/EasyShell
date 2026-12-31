//! Pure local one-time passcode (OTP / 2FA) detector for incoming notifications.
//! Runs strictly on-device; codes are never written to disk unless the user explicitly copies/pins them.

const STRONG_HINTS: &[&str] = &[
    "otp",
    "one-time",
    "one time",
    "passcode",
    "verification code",
    "security code",
    "login code",
    "sign-in code",
    "sign in code",
    "2fa",
    "two-factor",
    "doğrulama kodu",
    "dogrulama kodu",
    "tek kullanımlık",
    "tek kullanimlik",
    "tek seferlik",
    "şifreniz",
    "sifreniz",
    "رمز التحقق",
    "كلمة مرور لمرة واحدة",
    "验证码",
    "校验码",
    "动态码",
    "安全码",
    "認証コード",
    "確認コード",
    "ワンタイム",
    "인증번호",
    "인증코드",
    "код подтверждения",
    "одноразовый код",
    "bestätigungscode",
    "sicherheitscode",
    "código de verificación",
    "code de vérification",
];

const WEAK_HINTS: &[&str] = &["code", "verify", "login", "sign in", "kod", "şifre", "sifre", "código", "codigo", "код"];

fn normalize_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        // Turkish capital İ lowercases to "i\u{0307}" unless mapped explicitly.
        if c == 'İ' {
            out.push('i');
        } else {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

fn is_year(tok: &str) -> bool {
    tok.len() == 4 && tok.bytes().all(|b| b.is_ascii_digit()) && (tok.starts_with("19") || tok.starts_with("20"))
}

fn is_candidate(raw: &str) -> Option<String> {
    let clean: String = raw.chars().filter(|c| *c != '-' && *c != ' ').collect();
    if !(4..=8).contains(&clean.len()) {
        return None;
    }
    let digits = clean.bytes().filter(|b| b.is_ascii_digit()).count();
    if digits < 4 || !clean.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // Reject obvious calendar years, repeated noise, and money/percent contexts handled by caller.
    if is_year(&clean) {
        return None;
    }
    // Prefer pure digits or mixed uppercase alphanumeric with at least 4 digits.
    if digits == clean.len() || (clean.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()) && digits >= 4) {
        Some(clean)
    } else {
        None
    }
}

/// Extracts a likely 4–8 character OTP/2FA login code from notification `title` + `body`.
/// Returns `None` if the notification does not look like an authentication code message.
pub fn extract_otp_code(title: &str, body: &str) -> Option<String> {
    let combined = format!("{title} {body}");
    let lower = normalize_lower(&combined);
    let strong = STRONG_HINTS.iter().any(|h| lower.contains(h));
    let weak = WEAK_HINTS.iter().any(|h| lower.contains(h));
    if !strong && !weak {
        return None;
    }

    // Check hyphenated/spaced 3-3 or 4-4 codes first (e.g. "482-910").
    for tok in combined.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
        let trimmed = tok.trim_matches('-');
        if trimmed.is_empty() {
            continue;
        }
        // Reject currency/percent/version tokens.
        if trimmed.contains('.') {
            continue;
        }
        if let Some(code) = is_candidate(trimmed) {
            if strong || code.len() >= 6 {
                return Some(code);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::extract_otp_code;

    #[test]
    fn detects_multilingual_otp_and_ignores_false_positives() {
        assert_eq!(extract_otp_code("GitHub", "Your verification code is 482910.").as_deref(), Some("482910"));
        assert_eq!(extract_otp_code("Bank", "Use OTP 731-409 to sign in.").as_deref(), Some("731409"));
        assert_eq!(extract_otp_code("Doğrulama", "Tek kullanımlık şifreniz: 591244").as_deref(), Some("591244"));
        assert_eq!(extract_otp_code("Auth", "验证码 883421 5分钟内有效").as_deref(), Some("883421"));
        assert_eq!(extract_otp_code("Security", "Your 2FA code is AB1234").as_deref(), Some("AB1234"));
        assert_eq!(extract_otp_code("Release", "EasyShell 2026 notes ready"), None);
        assert_eq!(extract_otp_code("Promo", "Use code SAVE50 at checkout"), None);
        assert_eq!(extract_otp_code("Chat", "Meeting at 14:30 today"), None);
    }
}
