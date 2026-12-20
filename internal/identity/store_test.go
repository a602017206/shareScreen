package identity

import (
	"os"
	"path/filepath"
	"testing"
)

func TestNewStoreAndTrust(t *testing.T) {
	dir := t.TempDir()
	s, err := NewStore(dir, "测试机")
	if err != nil {
		t.Fatal(err)
	}
	if s.ID() == "" || s.Fingerprint() == "" {
		t.Fatal("缺少身份")
	}
	if err := s.Trust(TrustedPeer{DeviceID: "x", Name: "对方", Fingerprint: "abc", CertPEM: "c"}); err != nil {
		t.Fatal(err)
	}
	if !s.IsTrusted("abc") {
		t.Fatal("应已信任")
	}
	// reload
	s2, err := NewStore(dir, "测试机")
	if err != nil {
		t.Fatal(err)
	}
	if !s2.IsTrusted("abc") {
		t.Fatal("信任应持久化")
	}
	if _, err := os.Stat(filepath.Join(dir, "cert.pem")); err != nil {
		t.Fatal(err)
	}
}
