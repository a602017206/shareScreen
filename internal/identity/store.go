package identity

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/hex"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"math/big"
	"os"
	"path/filepath"
	"sync"
	"time"

	"github.com/google/uuid"
)

// Device 本机身份。
type Device struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}

// Store 管理设备身份、证书与信任列表。
type Store struct {
	mu       sync.RWMutex
	dir      string
	device   Device
	certPEM  []byte
	keyPEM   []byte
	tlsCert  tls.Certificate
	trusted  map[string]TrustedPeer // fingerprint -> peer
}

// TrustedPeer 已信任对端。
type TrustedPeer struct {
	DeviceID    string `json:"deviceId"`
	Name        string `json:"name"`
	Fingerprint string `json:"fingerprint"`
	CertPEM     string `json:"certPem"`
}

// NewStore 加载或创建身份。
func NewStore(dir string, displayName string) (*Store, error) {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	s := &Store{
		dir:     dir,
		trusted: map[string]TrustedPeer{},
	}
	if err := s.loadOrCreate(displayName); err != nil {
		return nil, err
	}
	if err := s.loadTrusted(); err != nil {
		return nil, err
	}
	return s, nil
}

func (s *Store) loadOrCreate(displayName string) error {
	devPath := filepath.Join(s.dir, "device.json")
	certPath := filepath.Join(s.dir, "cert.pem")
	keyPath := filepath.Join(s.dir, "key.pem")

	if b, err := os.ReadFile(devPath); err == nil {
		_ = json.Unmarshal(b, &s.device)
	}
	if s.device.ID == "" {
		s.device.ID = uuid.NewString()
	}
	if s.device.Name == "" {
		s.device.Name = displayName
	}
	if displayName != "" && s.device.Name == "" {
		s.device.Name = displayName
	}

	certPEM, err1 := os.ReadFile(certPath)
	keyPEM, err2 := os.ReadFile(keyPath)
	if err1 != nil || err2 != nil {
		certPEM, keyPEM, err := generateCert(s.device.ID, s.device.Name)
		if err != nil {
			return err
		}
		if err := os.WriteFile(certPath, certPEM, 0o644); err != nil {
			return err
		}
		if err := os.WriteFile(keyPath, keyPEM, 0o600); err != nil {
			return err
		}
		s.certPEM, s.keyPEM = certPEM, keyPEM
	} else {
		s.certPEM, s.keyPEM = certPEM, keyPEM
	}

	tlsCert, err := tls.X509KeyPair(s.certPEM, s.keyPEM)
	if err != nil {
		return err
	}
	s.tlsCert = tlsCert

	raw, _ := json.MarshalIndent(s.device, "", "  ")
	return os.WriteFile(devPath, raw, 0o644)
}

func generateCert(deviceID, name string) (certPEM, keyPEM []byte, err error) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, err
	}
	serial, err := rand.Int(rand.Reader, big.NewInt(1<<62))
	if err != nil {
		return nil, nil, err
	}
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName:   name,
			Organization: []string{"shareScreen"},
			SerialNumber: deviceID,
		},
		NotBefore:             time.Now().Add(-time.Hour),
		NotAfter:              time.Now().Add(10 * 365 * 24 * time.Hour),
		KeyUsage:              x509.KeyUsageDigitalSignature | x509.KeyUsageKeyEncipherment,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth, x509.ExtKeyUsageClientAuth},
		BasicConstraintsValid: true,
	}
	der, err := x509.CreateCertificate(rand.Reader, tmpl, tmpl, &key.PublicKey, key)
	if err != nil {
		return nil, nil, err
	}
	certPEM = pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der})
	keyBytes, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		return nil, nil, err
	}
	keyPEM = pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyBytes})
	return certPEM, keyPEM, nil
}

// ID / Name / Fingerprint / Certificate 访问器。
func (s *Store) ID() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.device.ID
}

func (s *Store) Name() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.device.Name
}

func (s *Store) SetName(name string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.device.Name = name
	raw, _ := json.MarshalIndent(s.device, "", "  ")
	return os.WriteFile(filepath.Join(s.dir, "device.json"), raw, 0o644)
}

func (s *Store) Fingerprint() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return FingerprintPEM(s.certPEM)
}

func (s *Store) Certificate() tls.Certificate {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.tlsCert
}

func (s *Store) CertPEM() []byte {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]byte, len(s.certPEM))
	copy(out, s.certPEM)
	return out
}

// FingerprintPEM 计算证书指纹。
func FingerprintPEM(certPEM []byte) string {
	block, _ := pem.Decode(certPEM)
	if block == nil {
		return ""
	}
	sum := sha256.Sum256(block.Bytes)
	return hex.EncodeToString(sum[:])
}

// FingerprintFromTLS 从 tls 证书取指纹。
func FingerprintFromTLS(cert *x509.Certificate) string {
	if cert == nil {
		return ""
	}
	sum := sha256.Sum256(cert.Raw)
	return hex.EncodeToString(sum[:])
}

func (s *Store) loadTrusted() error {
	path := filepath.Join(s.dir, "trusted.json")
	b, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	var list []TrustedPeer
	if err := json.Unmarshal(b, &list); err != nil {
		return err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.trusted = map[string]TrustedPeer{}
	for _, p := range list {
		s.trusted[p.Fingerprint] = p
	}
	return nil
}

func (s *Store) saveTrustedLocked() error {
	list := make([]TrustedPeer, 0, len(s.trusted))
	for _, p := range s.trusted {
		list = append(list, p)
	}
	raw, err := json.MarshalIndent(list, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(filepath.Join(s.dir, "trusted.json"), raw, 0o644)
}

// Trust 记住对端。
func (s *Store) Trust(peer TrustedPeer) error {
	if peer.Fingerprint == "" {
		return fmt.Errorf("缺少指纹")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.trusted[peer.Fingerprint] = peer
	return s.saveTrustedLocked()
}

// IsTrusted 是否已信任该指纹。
func (s *Store) IsTrusted(fp string) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	_, ok := s.trusted[fp]
	return ok
}

// TrustedList 返回信任列表。
func (s *Store) TrustedList() []TrustedPeer {
	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]TrustedPeer, 0, len(s.trusted))
	for _, p := range s.trusted {
		out = append(out, p)
	}
	return out
}

// TLSConfigServer 服务端 TLS（请求并校验客户端证书；未信任时仍完成握手，由业务层配对）。
func (s *Store) TLSConfigServer() *tls.Config {
	cert := s.Certificate()
	return &tls.Config{
		Certificates: []tls.Certificate{cert},
		MinVersion:   tls.VersionTLS13,
		ClientAuth:   tls.RequireAnyClientCert,
		NextProtos:   []string{"sharescreen"},
	}
}

// TLSConfigClient 客户端 TLS。
func (s *Store) TLSConfigClient() *tls.Config {
	cert := s.Certificate()
	return &tls.Config{
		Certificates:       []tls.Certificate{cert},
		MinVersion:         tls.VersionTLS13,
		InsecureSkipVerify: true, // 指纹在业务层校验
		NextProtos:         []string{"sharescreen"},
	}
}
