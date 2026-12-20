package cluster

import (
	"testing"

	"shareScreen/internal/protocol"
)

func TestEpochTakeover(t *testing.T) {
	s := New("a", "A", "darwin", "fp-a")
	s.UpsertMember(protocol.Member{DeviceID: "b", Name: "B", Online: true})
	s.controllerID = "b"
	s.SetOnline("b", false)
	if s.ControllerID() != "a" {
		t.Fatalf("controller=%s", s.ControllerID())
	}
	if s.Epoch() <= 1 {
		t.Fatalf("epoch=%d", s.Epoch())
	}
}

func TestApplyRemoteHigherEpoch(t *testing.T) {
	s := New("a", "A", "darwin", "fp-a")
	s.ApplyRemote(protocol.ClusterSync{
		ControllerID: "b",
		Epoch:        5,
		FocusID:      "b",
		Members: []protocol.Member{
			{DeviceID: "b", Name: "B", Online: true},
		},
	})
	if s.ControllerID() != "b" || s.Epoch() != 5 {
		t.Fatalf("ctrl=%s epoch=%d", s.ControllerID(), s.Epoch())
	}
}
