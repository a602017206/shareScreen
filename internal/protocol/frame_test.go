package protocol

import (
	"bytes"
	"testing"
)

func TestWriteReadFrame(t *testing.T) {
	var buf bytes.Buffer
	in := Hello{DeviceID: "abc", Name: "测试", Version: MajorVersion}
	if err := WriteFrame(&buf, TypeHello, in); err != nil {
		t.Fatal(err)
	}
	env, err := ReadFrame(&buf)
	if err != nil {
		t.Fatal(err)
	}
	if env.Type != TypeHello {
		t.Fatalf("type=%s", env.Type)
	}
	var out Hello
	if err := DecodePayload(env, &out); err != nil {
		t.Fatal(err)
	}
	if out.DeviceID != "abc" || out.Name != "测试" {
		t.Fatalf("%+v", out)
	}
}
