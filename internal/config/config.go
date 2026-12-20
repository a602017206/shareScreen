package config

import (
	"encoding/json"
	"os"
	"path/filepath"
	"sync"
)

const defaultLocale = "zh-CN"

// Data 为本地持久化配置。
type Data struct {
	Locale string `json:"locale"`
}

// Store 负责读写本地配置。
type Store struct {
	mu   sync.RWMutex
	data Data
	path string
}

// NewStore 创建配置存储。
func NewStore() *Store {
	return &Store{
		data: Data{Locale: defaultLocale},
		path: defaultPath(),
	}
}

func defaultPath() string {
	dir, err := os.UserConfigDir()
	if err != nil {
		dir = "."
	}
	return filepath.Join(dir, "shareScreen", "config.json")
}

// Load 从磁盘加载配置。
func (s *Store) Load() error {
	s.mu.Lock()
	defer s.mu.Unlock()

	b, err := os.ReadFile(s.path)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	var data Data
	if err := json.Unmarshal(b, &data); err != nil {
		return err
	}
	if data.Locale == "" {
		data.Locale = defaultLocale
	}
	s.data = data
	return nil
}

// Save 写入磁盘。
func (s *Store) Save() error {
	s.mu.RLock()
	defer s.mu.RUnlock()

	if err := os.MkdirAll(filepath.Dir(s.path), 0o755); err != nil {
		return err
	}
	b, err := json.MarshalIndent(s.data, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(s.path, b, 0o644)
}

// Locale 返回当前语言。
func (s *Store) Locale() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.data.Locale
}

// SetLocale 设置语言。
func (s *Store) SetLocale(locale string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if locale == "" {
		locale = defaultLocale
	}
	s.data.Locale = locale
}
