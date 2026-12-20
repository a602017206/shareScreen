package config

import "testing"

func TestDefaultLocale(t *testing.T) {
	s := NewStore()
	if s.Locale() != "zh-CN" {
		t.Fatalf("期望默认语言 zh-CN，实际 %s", s.Locale())
	}
}

func TestSetLocale(t *testing.T) {
	s := NewStore()
	s.SetLocale("en")
	if s.Locale() != "en" {
		t.Fatalf("期望 en，实际 %s", s.Locale())
	}
	s.SetLocale("")
	if s.Locale() != "zh-CN" {
		t.Fatalf("空值应回退 zh-CN，实际 %s", s.Locale())
	}
}
