//! The `system.nfs4_acl` attribute: an XDR list of `NFSv4` ACEs. The probe reads
//! it to see whether a folder hands anything on to the files created in it
//! (an inheritable ACE), which is what the owner rule's group-inheritance
//! test would need on an NFS mount.

/// `FILE_INHERIT_ACE`: new files inherit the ACE.
pub const FILE_INHERIT: u32 = 0x1;
/// `DIRECTORY_INHERIT_ACE`: new folders inherit the ACE.
pub const DIRECTORY_INHERIT: u32 = 0x2;
/// `NO_PROPAGATE_INHERIT_ACE`.
pub const NO_PROPAGATE_INHERIT: u32 = 0x4;
/// `INHERIT_ONLY_ACE`: the ACE does not apply to the folder itself.
pub const INHERIT_ONLY: u32 = 0x8;

/// One access control entry.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ace {
    /// 0 allow, 1 deny, 2 audit, 3 alarm.
    pub kind: u32,
    pub flags: u32,
    pub mask: u32,
    /// `OWNER@`, `GROUP@`, `EVERYONE@` or a name.
    pub who: String,
}

impl Ace {
    /// The ACE carries `FILE_INHERIT` or `DIRECTORY_INHERIT`.
    #[must_use]
    pub fn inheritable(&self) -> bool {
        self.flags & (FILE_INHERIT | DIRECTORY_INHERIT) != 0
    }
}

fn word(bytes: &[u8], at: usize) -> Result<u32, String> {
    let four: [u8; 4] = bytes
        .get(at..at + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or("the ACL ends inside a field")?;
    Ok(u32::from_be_bytes(four))
}

/// Parses the attribute's value: a count, then per ACE the type, flags, access
/// mask and the `who` string (length, bytes padded to four).
///
/// # Errors
///
/// A description when the value is not a well-formed list.
#[doc(hidden)]
pub fn parse_nfs4_acl(bytes: &[u8]) -> Result<Vec<Ace>, String> {
    let count = word(bytes, 0)? as usize;
    let mut at = 4;
    let mut aces = Vec::new();
    for _ in 0..count {
        let kind = word(bytes, at)?;
        let flags = word(bytes, at + 4)?;
        let mask = word(bytes, at + 8)?;
        let len = word(bytes, at + 12)? as usize;
        let who = bytes
            .get(at + 16..at + 16 + len)
            .ok_or("the ACL ends inside a name")?;
        aces.push(Ace {
            kind,
            flags,
            mask,
            who: String::from_utf8_lossy(who).into_owned(),
        });
        at += 16 + len.div_ceil(4) * 4;
        if at > bytes.len() {
            return Err("the ACL ends inside a name's padding".into());
        }
    }
    if at != bytes.len() {
        return Err(format!("{} bytes after the last ACE", bytes.len() - at));
    }
    Ok(aces)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn ace(kind: u32, flags: u32, mask: u32, who: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for n in [kind, flags, mask, u32::try_from(who.len()).unwrap()] {
            out.extend_from_slice(&n.to_be_bytes());
        }
        out.extend_from_slice(who.as_bytes());
        out.extend(std::iter::repeat_n(
            0u8,
            who.len().div_ceil(4) * 4 - who.len(),
        ));
        out
    }

    fn acl(aces: &[Vec<u8>]) -> Vec<u8> {
        let mut out = u32::try_from(aces.len()).unwrap().to_be_bytes().to_vec();
        for a in aces {
            out.extend_from_slice(a);
        }
        out
    }

    #[test]
    fn a_list_without_inheritance_has_none() {
        let value = acl(&[
            ace(0, 0, 0x001f_01ff, "OWNER@"),
            ace(0, 0, 0x0012_00a9, "EVERYONE@"),
        ]);
        let aces = parse_nfs4_acl(&value).unwrap();
        assert_eq!(aces.len(), 2);
        assert_eq!(aces[1].who, "EVERYONE@");
        assert!(aces.iter().all(|a| !a.inheritable()));
    }

    #[test]
    fn inherit_flags_are_seen_with_odd_length_names() {
        let value = acl(&[
            ace(0, 0, 0x1, "OWNER@"),
            ace(0, FILE_INHERIT | DIRECTORY_INHERIT, 0x1, "staff@example"),
            ace(0, INHERIT_ONLY | NO_PROPAGATE_INHERIT, 0x1, "g"),
        ]);
        let aces = parse_nfs4_acl(&value).unwrap();
        assert_eq!(aces.len(), 3);
        assert_eq!(aces[1].who, "staff@example");
        assert_eq!(
            aces.iter().map(Ace::inheritable).collect::<Vec<_>>(),
            [false, true, false]
        );
    }

    #[test]
    fn a_broken_value_is_an_error() {
        let value = acl(&[ace(0, 0, 0x1, "OWNER@")]);
        assert!(parse_nfs4_acl(&value[..value.len() - 2]).is_err());
        let mut extra = value.clone();
        extra.push(0);
        assert!(parse_nfs4_acl(&extra).is_err());
        assert!(parse_nfs4_acl(&[0, 0]).is_err());
        assert_eq!(parse_nfs4_acl(&0u32.to_be_bytes()).unwrap(), []);
    }
}
