package focus

import (
	"path/filepath"
	"testing"

	"shareScreen/internal/layout"
	"shareScreen/internal/protocol"
)

func TestEdgeCrossRightAndBack(t *testing.T) {
	g := layout.New(filepath.Join(t.TempDir(), "l.json"))
	g.SetNeighbor("a", layout.Right, "b")
	m := New("a", g, Screen{Width: 100, Height: 100})
	res := m.HandleLocal(protocol.InputEvent{Kind: protocol.InputMoveRel, DX: 1}, 99, 50)
	if !res.Suppress || res.Target != "b" || res.Enter == nil {
		t.Fatalf("%+v", res)
	}
	// move left on remote until left edge
	for i := 0; i < 200; i++ {
		res = m.HandleLocal(protocol.InputEvent{Kind: protocol.InputMoveRel, DX: -1}, 0, 0)
		if res.Home {
			break
		}
	}
	if !res.Home || m.FocusID() != "a" {
		t.Fatalf("expected home, got %+v focus=%s", res, m.FocusID())
	}
	// 从右侧邻居经左缘回家，本机光标应落在右缘附近
	if res.HomeX < 90 || res.HomeY < 1 {
		t.Fatalf("expected home cursor near right edge, got HomeX=%v HomeY=%v", res.HomeX, res.HomeY)
	}
}
