package discovery

import (
	"context"
	"fmt"
	"testing"
	"time"
)

// 回归：旧实现复用 entries 并在 Browse 返回后立刻 cancel，
// 会触发 zeroconf「close of closed channel」panic。
func TestBrowseMDNSNoDoubleClose(t *testing.T) {
	s := New("self-id-12345678", "test", "fp", 17890)
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()

	done := make(chan any, 1)
	go func() {
		defer func() { done <- recover() }()
		_ = s.browseMDNSOnce(ctx)
	}()

	select {
	case r := <-done:
		if r != nil {
			t.Fatalf("unexpected panic: %v", r)
		}
	case <-time.After(8 * time.Second):
		t.Fatal("browseMDNSOnce 超时未退出")
	}
}

func TestBrowseMDNSRestartNoPanic(t *testing.T) {
	s := New("self-id-12345678", "test", "fp", 17890)
	ctx, cancel := context.WithCancel(context.Background())

	done := make(chan any, 1)
	go func() {
		defer func() { done <- recover() }()
		// 连续两次 once，模拟循环复用错误路径下的重启
		_ = s.browseMDNSOnce(ctx)
		_ = s.browseMDNSOnce(ctx)
	}()

	time.Sleep(500 * time.Millisecond)
	cancel()

	select {
	case r := <-done:
		if r != nil {
			t.Fatalf("restart panic: %v", r)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("未退出: " + fmt.Sprint("timeout"))
	}
}
