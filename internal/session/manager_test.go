package session_test

import (
	"context"
	"net"
	"path/filepath"
	"testing"
	"time"

	"shareScreen/internal/cluster"
	"shareScreen/internal/identity"
	"shareScreen/internal/session"
)

func TestPairAndSync(t *testing.T) {
	dirA := t.TempDir()
	dirB := t.TempDir()
	aID, err := identity.NewStore(filepath.Join(dirA, "id"), "A")
	if err != nil {
		t.Fatal(err)
	}
	bID, err := identity.NewStore(filepath.Join(dirB, "id"), "B")
	if err != nil {
		t.Fatal(err)
	}

	aCluster := cluster.New(aID.ID(), aID.Name(), "darwin", aID.Fingerprint())
	bCluster := cluster.New(bID.ID(), bID.Name(), "windows", bID.Fingerprint())

	portA := freePort(t)
	portB := freePort(t)
	a := session.NewManager(aID, aCluster, portA)
	b := session.NewManager(bID, bCluster, portB)

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	if err := a.Start(ctx); err != nil {
		t.Fatal(err)
	}
	if err := b.Start(ctx); err != nil {
		t.Fatal(err)
	}
	defer a.Stop()
	defer b.Stop()

	code, _, err := a.BeginPairing()
	if err != nil {
		t.Fatal(err)
	}

	time.Sleep(50 * time.Millisecond)
	if err := b.Connect(ctx, "127.0.0.1", portA, code); err != nil {
		t.Fatal(err)
	}

	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		if aID.IsTrusted(bID.Fingerprint()) && bID.IsTrusted(aID.Fingerprint()) {
			break
		}
		time.Sleep(50 * time.Millisecond)
	}
	if !aID.IsTrusted(bID.Fingerprint()) || !bID.IsTrusted(aID.Fingerprint()) {
		t.Fatal("配对信任未完成")
	}
	if len(a.ConnectedIDs()) == 0 {
		t.Fatal("A 侧会话未建立")
	}
}

func freePort(t *testing.T) int {
	t.Helper()
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer ln.Close()
	return ln.Addr().(*net.TCPAddr).Port
}
