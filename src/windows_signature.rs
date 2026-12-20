//! Offline verification of the narrowly defined LumaThesis Windows release profile.
//! The leaf is pinned independently of the Ed25519 channel. This makes no Windows
//! trust-store, revocation or timestamp-chain decision. Use SignTool for OS policy.
use anyhow::{Context, Result, ensure};
use authenticode::{PeTrait, SPC_INDIRECT_DATA_OBJID, SpcIndirectDataContent};
use cms::{
    cert::{
        CertificateChoices,
        x509::{
            Certificate,
            ext::pkix::{ExtendedKeyUsage, KeyUsage},
        },
    },
    content_info::{CmsVersion, ContentInfo},
    signed_data::{SignedAttributes, SignedData, SignerIdentifier},
};
use der::{
    Any, Decode, DecodePem, Encode, Reader, SliceReader,
    asn1::{ObjectIdentifier as Oid, OctetString},
};
use object::read::pe::PeFile64;
use rsa::{
    RsaPublicKey, pkcs1v15, pkcs8::DecodePublicKey, signature::Verifier, traits::PublicKeyParts,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const LEAVES: &str = include_str!("../distribution/authenticode.pem");
const SHA256: Oid = Oid::new_unwrap("2.16.840.1.101.3.4.2.1");
const RSA: Oid = Oid::new_unwrap("1.2.840.113549.1.1.1");
const SHA256_RSA: Oid = Oid::new_unwrap("1.2.840.113549.1.1.11");
const CODE_SIGNING: Oid = Oid::new_unwrap("1.3.6.1.5.5.7.3.3");
const SIGNED_DATA: Oid = Oid::new_unwrap("1.2.840.113549.1.7.2");
const PE_IMAGE: Oid = Oid::new_unwrap("1.3.6.1.4.1.311.2.1.15");
const CONTENT_TYPE: Oid = Oid::new_unwrap("1.2.840.113549.1.9.3");
const MESSAGE_DIGEST: Oid = Oid::new_unwrap("1.2.840.113549.1.9.4");
const RFC3161: Oid = Oid::new_unwrap("1.3.6.1.4.1.311.3.3.1");

// authenticode uses digest 0.11 while the RustCrypto RSA verifier uses 0.10.
#[derive(Default)]
struct ImageHash(Sha256);
impl digest::Update for ImageHash {
    fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes)
    }
}

fn attribute(attrs: &SignedAttributes, oid: Oid) -> Result<&Any> {
    let mut matches = attrs.iter().filter(|a| a.oid == oid);
    let attr = matches.next().context("missing signed attribute")?;
    ensure!(
        matches.next().is_none() && attr.values.len() == 1,
        "ambiguous signed attribute"
    );
    attr.values.get(0).context("empty signed attribute")
}

fn image(bytes: &[u8]) -> Result<(SignedData, ImageHash)> {
    let pe = PeFile64::parse(bytes).map_err(|e| anyhow::anyhow!("invalid PE: {e}"))?;
    let cert = pe.certificate_table_range()?.context("unsigned PE")?;
    ensure!(
        cert.end == bytes.len()
            && cert.start.is_multiple_of(8)
            && (8..=1 << 20).contains(&cert.len()),
        "invalid WIN_CERTIFICATE range"
    );
    let table = &bytes[cert.clone()];
    let size = u32::from_le_bytes(table[..4].try_into()?) as usize;
    ensure!(
        (8..=table.len()).contains(&size)
            && size.next_multiple_of(8) == table.len()
            && table[4..8] == [0, 2, 2, 0],
        "expected one embedded PKCS#7 signature"
    );
    let mut reader = SliceReader::new(&table[8..size])?;
    let wrapper = ContentInfo::decode(&mut reader)?;
    let used = 8 + usize::try_from(reader.position())?;
    ensure!(
        wrapper.content_type == SIGNED_DATA
            && table.len() - used < 8
            && table[used..].iter().all(|&b| b == 0),
        "unexpected certificate data or padding"
    );

    // For this release format the headers and sections occupy a contiguous
    // prefix. No overlaps, unsigned gaps or certificates inside executable code.
    let mut end = pe.offsets()?.after_header;
    let mut ranges = (1..=pe.num_sections())
        .map(|n| pe.section_data_range(n))
        .collect::<Result<Vec<_>, _>>()?;
    ranges.sort_by_key(|r| r.start);
    for range in ranges.into_iter().filter(|r| !r.is_empty()) {
        ensure!(
            range.start == end && range.end <= cert.start,
            "invalid PE section layout"
        );
        end = range.end;
    }
    ensure!(end <= cert.start, "invalid certificate placement");
    let mut hash = ImageHash::default();
    authenticode::authenticode_digest(&pe, &mut hash)?;
    Ok((wrapper.content.decode_as()?, hash))
}

pub(crate) fn verify(bytes: &[u8]) -> Result<Value> {
    let (data, hash) = image(bytes)?;
    ensure!(
        data.version == CmsVersion::V1
            && data.signer_infos.0.len() == 1
            && data.digest_algorithms.len() == 1,
        "ambiguous signed data"
    );
    let signer = data.signer_infos.0.get(0).context("missing signer")?;
    ensure!(
        signer.version == CmsVersion::V1
            && signer.digest_alg.oid == SHA256
            && data.digest_algorithms.get(0) == Some(&signer.digest_alg)
            && matches!(signer.signature_algorithm.oid, RSA | SHA256_RSA),
        "expected RSA/SHA-256"
    );
    let SignerIdentifier::IssuerAndSerialNumber(ref id) = signer.sid else {
        anyhow::bail!("unexpected signer ID")
    };
    // A bridge release can include both the current and next public
    // certificates, while signing with the key trusted by existing clients.
    let leaves = LEAVES
        .split_inclusive("-----END CERTIFICATE-----")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(Certificate::from_pem)
        .collect::<Result<Vec<_>, _>>()?;
    let trusted = leaves
        .into_iter()
        .find(|c| {
            let tbs = &c.tbs_certificate;
            id.issuer == tbs.issuer && id.serial_number == tbs.serial_number
        })
        .context("unrecognized Authenticode signer")?;
    let tbs = &trusted.tbs_certificate;
    let certificates = data.certificates.context("missing signer certificate")?;
    ensure!(
        certificates
            .0
            .iter()
            .any(|entry| matches!(entry,CertificateChoices::Certificate(c) if c==&trusted)),
        "missing pinned certificate"
    );
    ensure!(
        tbs.get::<ExtendedKeyUsage>()?
            .is_some_and(|(_, eku)| eku.0.contains(&CODE_SIGNING))
            && tbs
                .get::<KeyUsage>()?
                .is_none_or(|(_, ku)| ku.digital_signature()),
        "certificate not for signing code"
    );

    let attrs = signer
        .signed_attrs
        .as_ref()
        .context("missing signed attributes")?;
    let info = data.encap_content_info;
    ensure!(
        info.econtent_type == SPC_INDIRECT_DATA_OBJID
            && attribute(attrs, CONTENT_TYPE)?.decode_as::<Oid>()? == SPC_INDIRECT_DATA_OBJID,
        "wrong signed content type"
    );
    let content = info.econtent.context("missing Authenticode content")?;
    let indirect = content.decode_as::<SpcIndirectDataContent>()?;
    ensure!(
        indirect.data.value_type == PE_IMAGE
            && indirect.message_digest.digest_algorithm.oid == SHA256,
        "wrong image digest profile"
    );
    let pe_digest = hash.0.finalize();
    ensure!(
        indirect.message_digest.digest.as_bytes() == &pe_digest[..],
        "Authenticode PE digest mismatch"
    );
    // PKCS#7 Authenticode hashes the value octets of SpcIndirectDataContent.
    let digest = attribute(attrs, MESSAGE_DIGEST)?.decode_as::<OctetString>()?;
    ensure!(
        digest.as_bytes() == &Sha256::digest(content.value())[..],
        "signed content digest mismatch"
    );
    let key = RsaPublicKey::from_public_key_der(&tbs.subject_public_key_info.to_der()?)?;
    ensure!(key.n().bits() >= 2048, "short signer key");
    let signature = pkcs1v15::Signature::try_from(signer.signature.as_bytes())?;
    pkcs1v15::VerifyingKey::<Sha256>::new(key)
        .verify(&attrs.to_der()?, &signature)
        .map_err(|_| anyhow::anyhow!("invalid Authenticode signature"))?;
    let timestamp = signer
        .unsigned_attrs
        .as_ref()
        .is_some_and(|a| a.iter().any(|v| v.oid == RFC3161));
    Ok(
        json!({"verified":true,"policy":"pinned_leaf","algorithm":"RSA-SHA256",
        "certificate_sha256":format!("{:x}",Sha256::digest(trusted.to_der()?)),
        "subject":tbs.subject.to_string(),"self_issued":tbs.issuer==tbs.subject,
        "image_sha256":format!("{pe_digest:x}"),"timestamp_attribute_present":timestamp,
        "timestamp_chain_checked":false,"system_trust_checked":false}),
    )
}
