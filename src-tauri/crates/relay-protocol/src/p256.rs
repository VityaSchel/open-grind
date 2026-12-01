use boring2::bn::BigNumContext;
use boring2::ec::{EcGroup, EcKey, EcPoint};
use boring2::nid::Nid;
use boring2::pkey::Public;

pub(crate) const FIELD_SIZE: usize = 32;
pub(crate) const POINT_SIZE: usize = 1 + 2 * FIELD_SIZE;
const UNCOMPRESSED_PREFIX: u8 = 0x04;

pub(crate) fn group() -> Option<EcGroup> {
	EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).ok()
}

pub(crate) fn public_key(uncompressed: &[u8]) -> Option<EcKey<Public>> {
	if uncompressed.len() != POINT_SIZE
		|| uncompressed[0] != UNCOMPRESSED_PREFIX
	{
		return None;
	}
	let group = group()?;
	let mut context = BigNumContext::new().ok()?;
	let point = EcPoint::from_bytes(&group, uncompressed, &mut context).ok()?;
	EcKey::from_public_key(&group, &point).ok()
}
