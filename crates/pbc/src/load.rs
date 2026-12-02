//! Chargement d'un fichier `.pbc` (spec, annexe A).
//!
//! Chaque taille annoncée par l'en-tête est comparée à la vraie taille du fichier avant
//! d'allouer quoi que ce soit (journal D-006).

use std::cmp::Ordering;

use crate::program::{LoadError, MAX_CODE_LEN, MAX_CONSTANTS, Program};

/// Les 4 premiers octets d'un fichier `.pbc` : `"PBC1"`.
const MAGIC: [u8; 4] = *b"PBC1";
/// Le seul octet de version accepté en v1.
const VERSION: u8 = 0x01;
/// Le seul octet de flags accepté en v1.
const FLAGS: u8 = 0x00;
/// Taille de l'en-tête : magic, version, flags et `const_count`.
const HEADER_LEN: usize = 8;
/// Taille d'une constante : un `i64` en big-endian.
const CONSTANT_LEN: usize = 8;
/// Taille du champ `code_len` : un `u32` en big-endian.
const CODE_LEN_FIELD: usize = 4;

/// Taille du plus gros fichier `.pbc` valide : 98 307 octets (A.1).
pub const MAX_FILE_LEN: usize =
    HEADER_LEN + CONSTANT_LEN * MAX_CONSTANTS + CODE_LEN_FIELD + MAX_CODE_LEN;

/// Transforme les octets d'un fichier `.pbc` en [`Program`] (A.1).
///
/// Si le fichier ne respecte pas A.1, renvoie une [`LoadError`] (la spec l'appelle
/// `BadHeader`, A.2). Les champs sont lus dans l'ordre du fichier. S'il manque des
/// octets pour lire un champ, l'erreur est [`LoadError::Truncated`]. Rien n'est alloué
/// tant qu'on n'a pas vérifié que le fichier a exactement la bonne taille.
pub fn load(bytes: &[u8]) -> Result<Program, LoadError> {
    // Les champs fixes de l'en-tête, aux positions du tableau A.1.
    if field::<4>(bytes, 0)? != MAGIC {
        return Err(LoadError::BadMagic);
    }
    let [version] = field::<1>(bytes, 4)?;
    if version != VERSION {
        return Err(LoadError::BadVersion);
    }
    let [flags] = field::<1>(bytes, 5)?;
    if flags != FLAGS {
        return Err(LoadError::BadFlags);
    }
    let const_count = usize::from(u16::from_be_bytes(field::<2>(bytes, 6)?));
    if const_count > MAX_CONSTANTS {
        return Err(LoadError::TooManyConstants);
    }

    // Avec les limites vérifiées au-dessus, ces calculs ne peuvent pas déborder, mais on
    // les vérifie quand même. Un débordement voudrait dire un fichier plus grand que la
    // mémoire : il est forcément tronqué.
    let constants_len = const_count
        .checked_mul(CONSTANT_LEN)
        .ok_or(LoadError::Truncated)?;
    // `code_len` se trouve juste après les constantes.
    let code_len_at = HEADER_LEN
        .checked_add(constants_len)
        .ok_or(LoadError::Truncated)?;
    let code_len = u32::from_be_bytes(field::<4>(bytes, code_len_at)?);
    let code_len = usize::try_from(code_len).map_err(|_| LoadError::BadCodeLength)?;
    if code_len == 0 || code_len > MAX_CODE_LEN {
        return Err(LoadError::BadCodeLength);
    }
    let code_at = code_len_at
        .checked_add(CODE_LEN_FIELD)
        .ok_or(LoadError::Truncated)?;
    let file_len = code_at.checked_add(code_len).ok_or(LoadError::Truncated)?;

    // A.1 : le fichier doit faire exactement la taille annoncée par ses champs.
    match bytes.len().cmp(&file_len) {
        Ordering::Less => return Err(LoadError::Truncated),
        Ordering::Greater => return Err(LoadError::TrailingBytes),
        Ordering::Equal => {}
    }

    // Toutes les tailles sont bonnes : on alloue maintenant, une seule fois, à la bonne
    // taille.
    let constant_bytes = bytes
        .get(HEADER_LEN..code_len_at)
        .ok_or(LoadError::Truncated)?;
    let mut constants = Vec::with_capacity(const_count);
    for chunk in constant_bytes.chunks_exact(CONSTANT_LEN) {
        let raw = <[u8; CONSTANT_LEN]>::try_from(chunk).map_err(|_| LoadError::Truncated)?;
        constants.push(i64::from_be_bytes(raw));
    }
    let code = bytes
        .get(code_at..file_len)
        .ok_or(LoadError::Truncated)?
        .to_vec();
    Program::from_parts(constants, code)
}

/// Lit les `N` octets à partir de `start`, ou renvoie `Truncated` si le fichier s'arrête
/// avant.
fn field<const N: usize>(bytes: &[u8], start: usize) -> Result<[u8; N], LoadError> {
    let end = start.checked_add(N).ok_or(LoadError::Truncated)?;
    let slice = bytes.get(start..end).ok_or(LoadError::Truncated)?;
    <[u8; N]>::try_from(slice).map_err(|_| LoadError::Truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Construit les octets d'un fichier `.pbc`, dans l'ordre de A.1.
    fn file(constants: &[i64], code: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC);
        bytes.push(VERSION);
        bytes.push(FLAGS);
        let const_count = u16::try_from(constants.len()).unwrap();
        bytes.extend_from_slice(&const_count.to_be_bytes());
        for constant in constants {
            bytes.extend_from_slice(&constant.to_be_bytes());
        }
        let code_len = u32::try_from(code.len()).unwrap();
        bytes.extend_from_slice(&code_len.to_be_bytes());
        bytes.extend_from_slice(code);
        bytes
    }

    /// Un fichier valide avec deux constantes et le code `CONST 1; HALT`.
    fn sample() -> Vec<u8> {
        file(&[7, -2], &[0x01, 0x00, 0x01, 0x00])
    }

    #[test]
    fn loads_a_file_without_constants() {
        let program = load(&file(&[], &[0x00])).unwrap();
        assert!(program.constants().is_empty());
        assert_eq!(program.code(), &[0x00]);
    }

    #[test]
    fn loads_a_file_with_constants() {
        let program = load(&sample()).unwrap();
        assert_eq!(program.constants(), &[7, -2]);
        assert_eq!(program.code(), &[0x01, 0x00, 0x01, 0x00]);
    }

    #[test]
    fn reads_every_field_big_endian() {
        // Écrit à la main, pour ne pas dépendre de `file`.
        let bytes = [
            0x50, 0x42, 0x43, 0x31, // magic "PBC1"
            0x01, 0x00, // version, flags
            0x00, 0x02, // const_count = 2
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, // constante 258
            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE, // constante -2
            0x00, 0x00, 0x00, 0x01, // code_len = 1
            0x00, // HALT
        ];
        let program = load(&bytes).unwrap();
        assert_eq!(program.constants(), &[258, -2]);
        assert_eq!(program.code(), &[0x00]);
    }

    #[test]
    fn loads_the_biggest_legal_file() {
        let bytes = file(&[i64::MIN; MAX_CONSTANTS], &[0x00; MAX_CODE_LEN]);
        assert_eq!(MAX_FILE_LEN, 98_307);
        assert_eq!(bytes.len(), MAX_FILE_LEN);
        let program = load(&bytes).unwrap();
        assert_eq!(program.constants().len(), MAX_CONSTANTS);
        assert_eq!(program.code().len(), MAX_CODE_LEN);
    }

    #[test]
    fn refuses_a_wrong_magic() {
        for at in 0..4 {
            let mut bytes = sample();
            bytes[at] ^= 0x20;
            assert_eq!(load(&bytes), Err(LoadError::BadMagic), "octet {at}");
        }
    }

    #[test]
    fn refuses_a_wrong_version() {
        for version in [0x00, 0x02, 0xFF] {
            let mut bytes = sample();
            bytes[4] = version;
            assert_eq!(load(&bytes), Err(LoadError::BadVersion), "{version:#04x}");
        }
    }

    #[test]
    fn refuses_nonzero_flags() {
        for flags in [0x01, 0x80, 0xFF] {
            let mut bytes = sample();
            bytes[5] = flags;
            assert_eq!(load(&bytes), Err(LoadError::BadFlags), "{flags:#04x}");
        }
    }

    #[test]
    fn refuses_more_than_4095_constants() {
        for const_count in [4096u16, u16::MAX] {
            let mut bytes = file(&[], &[0x00]);
            bytes[6..8].copy_from_slice(&const_count.to_be_bytes());
            assert_eq!(
                load(&bytes),
                Err(LoadError::TooManyConstants),
                "{const_count}"
            );
        }
    }

    #[test]
    fn refuses_an_empty_code() {
        assert_eq!(load(&file(&[], &[])), Err(LoadError::BadCodeLength));
    }

    #[test]
    fn refuses_a_code_longer_than_65535_bytes() {
        let bytes = file(&[], &[0x00; MAX_CODE_LEN + 1]);
        assert_eq!(load(&bytes), Err(LoadError::BadCodeLength));
    }

    #[test]
    fn refuses_a_huge_code_len_without_reading_it() {
        // code_len = u32::MAX, suivi d'un seul octet de code.
        let mut bytes = file(&[], &[0x00]);
        bytes[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(load(&bytes), Err(LoadError::BadCodeLength));
    }

    #[test]
    fn refuses_every_prefix_of_a_valid_file() {
        let bytes = sample();
        for len in 0..bytes.len() {
            assert_eq!(
                load(&bytes[..len]),
                Err(LoadError::Truncated),
                "préfixe de {len} octets"
            );
        }
    }

    #[test]
    fn refuses_trailing_bytes() {
        for extra in [1, 2, 100] {
            let mut bytes = sample();
            bytes.extend(std::iter::repeat_n(0x00, extra));
            assert_eq!(
                load(&bytes),
                Err(LoadError::TrailingBytes),
                "{extra} octets en trop"
            );
        }
    }

    #[test]
    fn refuses_a_header_that_announces_more_than_the_file_holds() {
        // 4095 constantes annoncées, aucune présente.
        let mut bytes = file(&[], &[0x00]);
        bytes[6..8].copy_from_slice(&4095u16.to_be_bytes());
        assert_eq!(load(&bytes), Err(LoadError::Truncated));

        // 65535 octets de code annoncés, un seul présent.
        let mut bytes = file(&[], &[0x00]);
        bytes[8..12].copy_from_slice(&65_535u32.to_be_bytes());
        assert_eq!(load(&bytes), Err(LoadError::Truncated));
    }

    /// Les `program.pbc` des cas `header` du corpus, recopiés octet par octet, car le
    /// corpus ne fait pas partie du dépôt.
    #[test]
    fn refuses_the_corpus_header_cases() {
        // 001-header-bad-magic : "PBC2".
        let bad_magic = [
            0x50, 0x42, 0x43, 0x32, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        ];
        // 002-header-nonzero-flags.
        let nonzero_flags = [
            0x50, 0x42, 0x43, 0x31, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        ];
        // 003-header-trailing-byte.
        let trailing_byte = [
            0x50, 0x42, 0x43, 0x31, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0xFF,
        ];

        assert_eq!(load(&bad_magic), Err(LoadError::BadMagic));
        assert_eq!(load(&nonzero_flags), Err(LoadError::BadFlags));
        assert_eq!(load(&trailing_byte), Err(LoadError::TrailingBytes));
        // Sans son octet en trop, le troisième fichier est valide.
        assert!(load(&trailing_byte[..13]).is_ok());
        // La spec rapporte toutes ces erreurs sous une seule faute.
        assert_eq!(LoadError::FAULT_NAME, "BadHeader");
    }
}
