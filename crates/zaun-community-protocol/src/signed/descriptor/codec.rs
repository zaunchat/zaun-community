//! Canonical encoding of the descriptor (fields 1–25 in table order).

use super::CommunityDescriptor;
use super::rules::{
    CATEGORIES_MAX, CATEGORY_BYTES, CONTACT_BYTES, DESCRIPTION_BYTES, LANGUAGE_BYTES,
    LANGUAGES_MAX, LINK_BYTES, LINKS_MAX, MODERATION_BYTES, NAME_BYTES, ROTATIONS_MAX, RULE_BYTES,
    RULES_MAX,
};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::signed::fields::{
    decode_checked, encode_checked, get_opt_string, get_strings, put_opt_string, put_strings,
};
use crate::signed::object::{FORMAT_V1, read_format};

impl Encode for CommunityDescriptor {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        encode_checked(self.rules())?;
        w.u8(FORMAT_V1);
        w.put(&self.community_id)?;
        w.u64(self.revision);
        w.put(&self.root_public_key)?;
        w.put(&self.genesis_next_hash)?;
        w.put(&self.next_root_hash)?;
        w.list(&self.rotations, ROTATIONS_MAX, Writer::put)?;
        w.u8(self.min_suite);
        w.string(&self.name, NAME_BYTES)?;
        put_opt_string(w, self.description.as_ref(), DESCRIPTION_BYTES)?;
        w.option(self.icon.as_ref(), Writer::put)?;
        put_strings(w, &self.languages, LANGUAGES_MAX, LANGUAGE_BYTES)?;
        put_strings(w, &self.categories, CATEGORIES_MAX, CATEGORY_BYTES)?;
        put_strings(w, &self.rules, RULES_MAX, RULE_BYTES)?;
        put_opt_string(w, self.moderation_policy.as_ref(), MODERATION_BYTES)?;
        put_opt_string(w, self.operator_contact.as_ref(), CONTACT_BYTES)?;
        put_opt_string(w, self.abuse_contact.as_ref(), CONTACT_BYTES)?;
        w.put(&self.admission_summary)?;
        w.put(&self.discovery)?;
        w.u16(self.protocol_min);
        w.u16(self.protocol_max);
        w.put(&self.owner_member_key)?;
        w.option(self.delegation.as_ref(), Writer::put)?;
        put_strings(w, &self.public_channel_links, LINKS_MAX, LINK_BYTES)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for CommunityDescriptor {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        let value = Self {
            community_id: r.get()?,
            revision: r.u64()?,
            root_public_key: r.get()?,
            genesis_next_hash: r.get()?,
            next_root_hash: r.get()?,
            rotations: r.list(ROTATIONS_MAX, Reader::get)?,
            min_suite: r.u8()?,
            name: r.string(NAME_BYTES)?.to_owned(),
            description: get_opt_string(r, DESCRIPTION_BYTES)?,
            icon: r.option(Reader::get)?,
            languages: get_strings(r, LANGUAGES_MAX, LANGUAGE_BYTES)?,
            categories: get_strings(r, CATEGORIES_MAX, CATEGORY_BYTES)?,
            rules: get_strings(r, RULES_MAX, RULE_BYTES)?,
            moderation_policy: get_opt_string(r, MODERATION_BYTES)?,
            operator_contact: get_opt_string(r, CONTACT_BYTES)?,
            abuse_contact: get_opt_string(r, CONTACT_BYTES)?,
            admission_summary: r.get()?,
            discovery: r.get()?,
            protocol_min: r.u16()?,
            protocol_max: r.u16()?,
            owner_member_key: r.get()?,
            delegation: r.option(Reader::get)?,
            public_channel_links: get_strings(r, LINKS_MAX, LINK_BYTES)?,
            issued_at: r.u64()?,
        };
        decode_checked(value, Self::rules)
    }
}
