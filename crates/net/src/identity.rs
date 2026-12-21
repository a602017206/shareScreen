//! 设备身份、自签 X.509 证书、SHA-256 指纹与信任存储。
//!
//! 信任模型采用局域网 TOFU + 配对码：TLS 1.3 握手双方强制互发证书并校验密码学签名，
//! 证书指纹是否在信任列表由握手层结合 `PairRequest` 或已持久化的 `trusted.json` 裁决。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    DigitallySignedStruct, DistinguishedName as RustlsDn, Error as RustlsError, SignatureScheme,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::NetError;

/// 用于 QUIC ALPN 协商的应用协议标识。
pub const ALPN_SHARESCREEN: &[u8] = b"sharescreen/1";

/// 持久化到 `identity.json` 的设备基础身份。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityMeta {
    device_id: String,
    name: String,
}

/// 已配对信任的对端设备记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedPeer {
    /// 对端设备唯一标识。
    pub device_id: String,
    /// 对端设备可读名称。
    pub name: String,
    /// 对端证书 SHA-256 指纹（小写十六进制）。
    pub fingerprint: String,
    /// 最近一次成功连接的主机地址（IP 或 Tailscale MagicDNS 主机名）。
    #[serde(default)]
    pub last_host: Option<String>,
    /// 最近一次成功连接的 QUIC 端口。
    #[serde(default)]
    pub last_port: Option<u16>,
}

/// 设备身份与已信任列表存储。
pub struct IdentityStore {
    dir: PathBuf,
    device_id: String,
    name: String,
    fingerprint: String,
    cert_der: CertificateDer<'static>,
    key_der: Vec<u8>,
    trusted: RwLock<BTreeMap<String, TrustedPeer>>,
}

impl IdentityStore {
    /// 在 `dir` 加载已有身份与证书；不存在时自动生成并落盘。
    ///
    /// # Errors
    /// 创建目录、生成证书或读写身份文件失败时返回 [`NetError`]。
    pub fn load_or_create(dir: &Path, default_name: &str) -> Result<Self, NetError> {
        fs::create_dir_all(dir)?;

        let meta_path = dir.join("identity.json");
        let meta = if meta_path.exists() {
            let raw = fs::read_to_string(&meta_path)?;
            serde_json::from_str::<IdentityMeta>(&raw)?
        } else {
            let created = IdentityMeta {
                device_id: Uuid::new_v4().to_string(),
                name: default_name.to_owned(),
            };
            fs::write(&meta_path, serde_json::to_string_pretty(&created)?)?;
            created
        };

        let cert_path = dir.join("cert.pem");
        let key_path = dir.join("key.pem");
        let (cert_der, key_der) = if cert_path.exists() && key_path.exists() {
            let cert = CertificateDer::from_pem_file(&cert_path)
                .map_err(|e| NetError::Tls(format!("读取设备证书失败: {e}")))?;
            let key = PrivateKeyDer::from_pem_file(&key_path)
                .map_err(|e| NetError::Tls(format!("读取设备私钥失败: {e}")))?;
            (cert, key.secret_der().to_vec())
        } else {
            generate_and_save_cert(&meta.device_id, &cert_path, &key_path)?
        };

        let fingerprint = fingerprint_der(cert_der.as_ref());

        let trusted_path = dir.join("trusted.json");
        let trusted_map = if trusted_path.exists() {
            let raw = fs::read_to_string(&trusted_path)?;
            let list: Vec<TrustedPeer> = serde_json::from_str(&raw).unwrap_or_default();
            list.into_iter()
                .map(|p| (p.fingerprint.clone(), p))
                .collect()
        } else {
            BTreeMap::new()
        };

        Ok(Self {
            dir: dir.to_path_buf(),
            device_id: meta.device_id,
            name: meta.name,
            fingerprint,
            cert_der,
            key_der,
            trusted: RwLock::new(trusted_map),
        })
    }

    /// 本机设备唯一 ID。
    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// 本机设备显示名称。
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 本机证书 SHA-256 指纹（小写十六进制）。
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// 判断给定指纹是否已配对信任。
    #[must_use]
    pub fn is_trusted(&self, fingerprint: &str) -> bool {
        if fingerprint.is_empty() {
            return false;
        }
        let guard = self
            .trusted
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.contains_key(fingerprint)
    }

    /// 持久化一条新的信任设备记录（若已存在则保留既有 `last_host`/`last_port` 除非新值已设置）。
    ///
    /// # Errors
    /// 写入 `trusted.json` 失败时返回 [`NetError`]。
    pub fn trust(&self, mut peer: TrustedPeer) -> Result<(), NetError> {
        let list: Vec<TrustedPeer> = {
            let mut guard = self
                .trusted
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(prev) = guard.get(&peer.fingerprint) {
                if peer.last_host.is_none() {
                    peer.last_host.clone_from(&prev.last_host);
                }
                if peer.last_port.is_none() {
                    peer.last_port = prev.last_port;
                }
            }
            guard.insert(peer.fingerprint.clone(), peer);
            guard.values().cloned().collect()
        };
        let path = self.dir.join("trusted.json");
        fs::write(path, serde_json::to_string_pretty(&list)?)?;
        Ok(())
    }

    /// 更新已信任设备最近一次可达的主机地址与端口（用于 Tailscale / 手动直连断线重连）。
    ///
    /// # Errors
    /// 写入 `trusted.json` 失败时返回 [`NetError`]。
    pub fn update_endpoint(
        &self,
        fingerprint: &str,
        host: &str,
        port: u16,
    ) -> Result<(), NetError> {
        let trimmed = host.trim();
        if trimmed.is_empty() || port == 0 {
            return Ok(());
        }
        let list: Option<Vec<TrustedPeer>> = {
            let mut guard = self
                .trusted
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = guard.get_mut(fingerprint) {
                entry.last_host = Some(trimmed.to_owned());
                entry.last_port = Some(port);
                Some(guard.values().cloned().collect())
            } else {
                None
            }
        };
        if let Some(list) = list {
            let path = self.dir.join("trusted.json");
            fs::write(path, serde_json::to_string_pretty(&list)?)?;
        }
        Ok(())
    }

    /// 返回全部已信任对端列表。
    #[must_use]
    pub fn trusted_list(&self) -> Vec<TrustedPeer> {
        let guard = self
            .trusted
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.values().cloned().collect()
    }

    /// 构造 QUIC 服务端配置（强制 mTLS 客户端证书与 ALPN）。
    ///
    /// # Errors
    /// TLS 配置初始化失败时返回 [`NetError::Tls`]。
    pub fn quic_server_config(&self) -> Result<quinn::ServerConfig, NetError> {
        let provider = ring_provider();
        let verifier = Arc::new(TofuClientCertVerifier::new(&provider));
        let key = PrivateKeyDer::try_from(self.key_der.clone())
            .map_err(|e| NetError::Tls(format!("解析服务端私钥失败: {e}")))?;

        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| NetError::Tls(e.to_string()))?
            .with_client_cert_verifier(verifier)
            .with_single_cert(vec![self.cert_der.clone()], key)
            .map_err(|e| NetError::Tls(e.to_string()))?;
        tls.alpn_protocols = vec![ALPN_SHARESCREEN.to_vec()];

        let quic_tls = QuicServerConfig::try_from(tls)
            .map_err(|e| NetError::Tls(format!("构造 QUIC 服务端 TLS 失败: {e}")))?;
        let mut server = quinn::ServerConfig::with_crypto(Arc::new(quic_tls));
        server.transport_config(Arc::new(default_transport_config()));
        Ok(server)
    }

    /// 构造 QUIC 客户端配置（携带本机证书进行 mTLS 握手）。
    ///
    /// # Errors
    /// TLS 配置初始化失败时返回 [`NetError::Tls`]。
    pub fn quic_client_config(&self) -> Result<quinn::ClientConfig, NetError> {
        let provider = ring_provider();
        let verifier = Arc::new(TofuServerCertVerifier::new(&provider));
        let key = PrivateKeyDer::try_from(self.key_der.clone())
            .map_err(|e| NetError::Tls(format!("解析客户端私钥失败: {e}")))?;

        let mut tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| NetError::Tls(e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_auth_cert(vec![self.cert_der.clone()], key)
            .map_err(|e| NetError::Tls(e.to_string()))?;
        tls.alpn_protocols = vec![ALPN_SHARESCREEN.to_vec()];

        let quic_tls = QuicClientConfig::try_from(tls)
            .map_err(|e| NetError::Tls(format!("构造 QUIC 客户端 TLS 失败: {e}")))?;
        let mut client = quinn::ClientConfig::new(Arc::new(quic_tls));
        client.transport_config(Arc::new(default_transport_config()));
        Ok(client)
    }
}

/// 构造 `ring` 密码学提供方（避免在 Windows 上引入 `aws-lc-rs` 的 CMake/NASM 编译依赖）。
#[allow(deprecated)]
fn ring_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// 计算 DER 证书的 SHA-256 小写十六进制指纹。
#[must_use]
pub fn fingerprint_der(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    hex::encode(digest)
}

fn default_transport_config() -> quinn::TransportConfig {
    let mut cfg = quinn::TransportConfig::default();
    if let Ok(idle) = quinn::IdleTimeout::try_from(Duration::from_secs(12)) {
        cfg.max_idle_timeout(Some(idle));
    }
    cfg.keep_alive_interval(Some(Duration::from_secs(2)));
    cfg
}

fn generate_and_save_cert(
    device_id: &str,
    cert_path: &Path,
    key_path: &Path,
) -> Result<(CertificateDer<'static>, Vec<u8>), NetError> {
    let key_pair = KeyPair::generate().map_err(|e| NetError::Tls(format!("生成密钥失败: {e}")))?;
    let mut params = CertificateParams::new(vec![
        "sharescreen.local".to_owned(),
        "localhost".to_owned(),
        device_id.to_owned(),
    ])
    .map_err(|e| NetError::Tls(format!("构造证书参数失败: {e}")))?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, device_id);
    dn.push(DnType::OrganizationName, "shareScreen");
    params.distinguished_name = dn;

    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| NetError::Tls(format!("签发自签名证书失败: {e}")))?;

    fs::write(cert_path, cert.pem())?;
    fs::write(key_path, key_pair.serialize_pem())?;

    let cert_der = cert.der().clone();
    let key_der = key_pair.serialize_der();
    Ok((cert_der, key_der))
}

/// TOFU 服务端证书校验器：验证 TLS 1.3 握手签名真实性，具体指纹信任在控制流握手层核验。
#[derive(Debug)]
struct TofuServerCertVerifier {
    algs: WebPkiSupportedAlgorithms,
}

impl TofuServerCertVerifier {
    fn new(provider: &CryptoProvider) -> Self {
        Self {
            algs: provider.signature_verification_algorithms,
        }
    }
}

impl ServerCertVerifier for TofuServerCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// TOFU 客户端证书校验器：强制客户端提供证书并验证 TLS 1.3 签名，指纹信任由上层配对/信任列表控制。
#[derive(Debug)]
struct TofuClientCertVerifier {
    algs: WebPkiSupportedAlgorithms,
}

impl TofuClientCertVerifier {
    fn new(provider: &CryptoProvider) -> Self {
        Self {
            algs: provider.signature_verification_algorithms,
        }
    }
}

impl ClientCertVerifier for TofuClientCertVerifier {
    fn root_hint_subjects(&self) -> &[RustlsDn] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, RustlsError> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_persists_cert_and_trusted_peers() {
        let dir = std::env::temp_dir().join(format!("sharescreen-id-test-{}", Uuid::new_v4()));
        let store1 = IdentityStore::load_or_create(&dir, "MacA").expect("create identity");
        assert!(!store1.device_id().is_empty());
        assert_eq!(store1.fingerprint().len(), 64);
        assert!(store1.quic_server_config().is_ok());
        assert!(store1.quic_client_config().is_ok());

        store1
            .trust(TrustedPeer {
                device_id: "peer-1".to_owned(),
                name: "WinB".to_owned(),
                fingerprint: "abcd".to_owned(),
                last_host: Some("100.64.0.2".to_owned()),
                last_port: Some(17890),
            })
            .expect("trust peer");

        let store2 = IdentityStore::load_or_create(&dir, "Ignored").expect("reload identity");
        assert_eq!(store2.device_id(), store1.device_id());
        assert_eq!(store2.fingerprint(), store1.fingerprint());
        assert!(store2.is_trusted("abcd"));

        let _ = fs::remove_dir_all(&dir);
    }
}
