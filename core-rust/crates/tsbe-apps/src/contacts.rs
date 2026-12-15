//! Ported from `apps/system/telephony.ts` (contacts half).
//!
//! vCard reading and writing, phone normalisation, duplicate merging and search.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contact {
    pub name: String,
    pub phones: Vec<String>,
    pub emails: Vec<String>,
    pub organization: String,
}

pub fn parse_vcard(text: &str) -> Vec<Contact> {
    let unfolded = text.replace("\r\n ", "").replace("\n ", "");
    let mut contacts = Vec::new();
    let mut current: Option<Contact> = None;
    for line in unfolded.lines() {
        let line = line.trim();
        let upper = line.to_uppercase();
        if upper == "BEGIN:VCARD" {
            current = Some(Contact::default());
            continue;
        }
        if upper == "END:VCARD" {
            if let Some(contact) = current.take() {
                contacts.push(contact);
            }
            continue;
        }
        let contact = match current.as_mut() {
            Some(contact) => contact,
            None => continue,
        };
        let (raw_key, value) = match line.split_once(':') {
            Some(pair) => pair,
            None => continue,
        };
        let key = raw_key.split(';').next().unwrap_or("").to_uppercase();
        let value = value
            .replace("\\,", ",")
            .replace("\\;", ";")
            .replace("\\n", "\n")
            .trim()
            .to_string();
        match key.as_str() {
            "FN" => contact.name = value,
            "N" if contact.name.is_empty() => {
                let parts: Vec<&str> = value.split(';').collect();
                let family = parts.first().copied().unwrap_or("");
                let given = parts.get(1).copied().unwrap_or("");
                contact.name = format!("{} {}", given, family).trim().to_string();
            }
            "TEL" => contact.phones.push(value),
            "EMAIL" => contact.emails.push(value),
            "ORG" => contact.organization = value.replace(';', " ").trim().to_string(),
            _ => {}
        }
    }
    if let Some(contact) = current {
        contacts.push(contact);
    }
    contacts
}

pub fn serialize_vcard(contacts: &[Contact]) -> String {
    let mut out = String::new();
    for contact in contacts {
        out.push_str("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        out.push_str(&format!("FN:{}\r\n", contact.name));
        if !contact.organization.is_empty() {
            out.push_str(&format!("ORG:{}\r\n", contact.organization));
        }
        for phone in &contact.phones {
            out.push_str(&format!("TEL;TYPE=CELL:{}\r\n", phone));
        }
        for email in &contact.emails {
            out.push_str(&format!("EMAIL:{}\r\n", email));
        }
        out.push_str("END:VCARD\r\n");
    }
    out
}

/// Keeps a leading +country code, drops formatting and normalises a national 0.
pub fn normalize_phone(raw: &str, country_code: &str) -> String {
    let mut digits: String = raw
        .chars()
        .filter(|ch| ch.is_ascii_digit() || *ch == '+')
        .collect();
    let had_plus = digits.starts_with('+');
    if digits.starts_with("00") && !had_plus {
        digits = format!("+{}", &digits[2..]);
    } else if had_plus {
        digits = digits.trim_start_matches('+').to_string();
        digits.insert(0, '+');
    }
    if digits.starts_with('+') {
        return format!("+{}", digits[1..].trim_start_matches('0'));
    }
    let digits = digits.trim_start_matches('0').to_string();
    format!("+{}{}", country_code.trim_start_matches('+'), digits)
}

/// Merges contacts that share a normalised name or phone number.
pub fn merge_duplicates(contacts: &[Contact]) -> Vec<Contact> {
    let mut out: Vec<Contact> = Vec::new();
    for contact in contacts {
        let duplicate = out.iter_mut().find(|existing| {
            (!contact.name.is_empty() && existing.name.eq_ignore_ascii_case(&contact.name))
                || contact.phones.iter().any(|phone| {
                    let normal = normalize_phone(phone, "1");
                    existing.phones.iter().any(|other| normalize_phone(other, "1") == normal)
                })
        });
        match duplicate {
            Some(existing) => {
                for phone in &contact.phones {
                    if !existing.phones.contains(phone) {
                        existing.phones.push(phone.clone());
                    }
                }
                for email in &contact.emails {
                    if !existing.emails.contains(email) {
                        existing.emails.push(email.clone());
                    }
                }
                if existing.name.is_empty() {
                    existing.name = contact.name.clone();
                }
            }
            None => out.push(contact.clone()),
        }
    }
    out
}

pub fn search_contacts<'a>(contacts: &'a [Contact], query: &str) -> Vec<&'a Contact> {
    let needle = query.to_lowercase();
    let digits: String = query.chars().filter(|ch| ch.is_ascii_digit()).collect();
    contacts
        .iter()
        .filter(|contact| {
            contact.name.to_lowercase().contains(&needle)
                || contact.emails.iter().any(|email| email.to_lowercase().contains(&needle))
                || (!digits.is_empty()
                    && contact.phones.iter().any(|phone| {
                        phone.chars().filter(|ch| ch.is_ascii_digit()).collect::<String>().contains(&digits)
                    }))
        })
        .collect()
}

pub const VCARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ada Lovelace\r\nORG:Analytical\r\nTEL;TYPE=CELL:+1 (555) 010-9999\r\nEMAIL:ada@example.com\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:3.0\r\nN:Lovelace;Ada;;;\r\nTEL:5550109999\r\nEND:VCARD\r\n";

pub struct ContactsApp;

impl crate::AppFeature for ContactsApp {
    fn id(&self) -> u32 {
        38
    }
    fn key(&self) -> &'static str {
        "contacts"
    }
    fn name(&self) -> &'static str {
        "Contacts"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseVCard", "serializeVCard", "normalizePhone", "mergeDuplicates", "searchContacts"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "vCard and phone rules are real; the host reads the address book."
    }
    fn run(&self, c: &mut Checks) {
        let contacts = parse_vcard(VCARD);
        c.eq_usize("both cards are read", contacts.len(), 2);
        c.eq_str("the formatted name is read", contacts.first().map(|x| x.name.as_str()).unwrap_or(""), "Ada Lovelace");
        c.eq_str("the organisation is read", contacts.first().map(|x| x.organization.as_str()).unwrap_or(""), "Analytical");
        c.eq_usize("the phone is kept", contacts.first().map(|x| x.phones.len()).unwrap_or(0), 1);
        c.eq_str(
            "a structured name is assembled",
            contacts.get(1).map(|x| x.name.as_str()).unwrap_or(""),
            "Ada Lovelace",
        );
        c.ok("a truncated card yields what was read", parse_vcard("BEGIN:VCARD\nFN:Solo").len() == 1);

        c.eq_str("formatting is stripped", &normalize_phone("+1 (555) 010-9999", "1"), "+15550109999");
        c.eq_str("a national zero is replaced by the country code", &normalize_phone("0555 010999", "44"), "+44555010999");
        c.eq_str("an international 00 prefix becomes plus", &normalize_phone("0044 20 7000", "44"), "+44207000");

        let written = serialize_vcard(&contacts);
        c.ok("the writer emits a card", written.contains("BEGIN:VCARD"));
        c.ok("and a telephone line", written.contains("TEL;TYPE=CELL:+1 (555) 010-9999"));
        c.ok("and a version", written.contains("VERSION:3.0"));
        let round = parse_vcard(&written);
        c.eq_usize("a written card reads back", round.len(), 2);
        c.eq_str("with its name", round.first().map(|x| x.name.as_str()).unwrap_or(""), "Ada Lovelace");

        let merged = merge_duplicates(&contacts);
        c.eq_usize("the same person is not stored twice", merged.len(), 1);
        c.eq_usize("and both numbers survive", merged.first().map(|x| x.phones.len()).unwrap_or(0), 2);

        c.eq_usize("a name search finds a contact", search_contacts(&contacts, "ada").len(), 2);
        c.eq_usize("a number search finds both cards for the same person", search_contacts(&contacts, "010-9999").len(), 2);
        c.eq_usize("an unknown search finds nothing", search_contacts(&contacts, "zzz").len(), 0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ContactsApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
