package layout

import (
	"path/filepath"
	"testing"
)

func TestSetNeighborBidirectional(t *testing.T) {
	g := New(filepath.Join(t.TempDir(), "layout.json"))
	g.SetNeighbor("a", Right, "b")
	if n, ok := g.Neighbor("a", Right); !ok || n != "b" {
		t.Fatalf("a.right=%s ok=%v", n, ok)
	}
	if n, ok := g.Neighbor("b", Left); !ok || n != "a" {
		t.Fatalf("b.left=%s ok=%v", n, ok)
	}
	if err := g.Save(); err != nil {
		t.Fatal(err)
	}
	g2 := New(g.path)
	if err := g2.Load(); err != nil {
		t.Fatal(err)
	}
	if n, ok := g2.Neighbor("a", Right); !ok || n != "b" {
		t.Fatal("load failed")
	}
}
