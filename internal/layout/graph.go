package layout

import (
	"encoding/json"
	"os"
	"sync"
)

// Side 邻接方向。
type Side string

const (
	Left  Side = "left"
	Right Side = "right"
	Up    Side = "up"
	Down  Side = "down"
)

// Graph 屏幕邻接图。
type Graph struct {
	mu    sync.RWMutex
	path  string
	edges map[string]map[Side]string // deviceID -> side -> neighborID
}

// New 创建布局图。
func New(path string) *Graph {
	return &Graph{
		path:  path,
		edges: map[string]map[Side]string{},
	}
}

// Load 从磁盘加载。
func (g *Graph) Load() error {
	b, err := os.ReadFile(g.path)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	var raw map[string]map[string]string
	if err := json.Unmarshal(b, &raw); err != nil {
		return err
	}
	g.mu.Lock()
	defer g.mu.Unlock()
	g.edges = map[string]map[Side]string{}
	for id, sides := range raw {
		g.edges[id] = map[Side]string{}
		for s, n := range sides {
			g.edges[id][Side(s)] = n
		}
	}
	return nil
}

// Save 持久化。
func (g *Graph) Save() error {
	g.mu.RLock()
	raw := map[string]map[string]string{}
	for id, sides := range g.edges {
		raw[id] = map[string]string{}
		for s, n := range sides {
			raw[id][string(s)] = n
		}
	}
	g.mu.RUnlock()
	b, err := json.MarshalIndent(raw, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(g.path, b, 0o644)
}

// SetNeighbor 设置 A 的 side 邻接为 B，并自动设置反向边。
func (g *Graph) SetNeighbor(a string, side Side, b string) {
	g.mu.Lock()
	defer g.mu.Unlock()
	if g.edges[a] == nil {
		g.edges[a] = map[Side]string{}
	}
	if g.edges[b] == nil {
		g.edges[b] = map[Side]string{}
	}
	// clear previous reverse if any
	if old, ok := g.edges[a][side]; ok && old != b {
		if g.edges[old] != nil {
			delete(g.edges[old], opposite(side))
		}
	}
	g.edges[a][side] = b
	g.edges[b][opposite(side)] = a
}

// ClearDevice 移除某设备相关边。
func (g *Graph) ClearDevice(id string) {
	g.mu.Lock()
	defer g.mu.Unlock()
	if sides, ok := g.edges[id]; ok {
		for s, n := range sides {
			if g.edges[n] != nil {
				delete(g.edges[n], opposite(s))
			}
		}
		delete(g.edges, id)
	}
}

// Neighbor 查询邻居。
func (g *Graph) Neighbor(id string, side Side) (string, bool) {
	g.mu.RLock()
	defer g.mu.RUnlock()
	n, ok := g.edges[id][side]
	return n, ok
}

// Snapshot 返回可序列化快照。
func (g *Graph) Snapshot() map[string]map[string]string {
	g.mu.RLock()
	defer g.mu.RUnlock()
	out := map[string]map[string]string{}
	for id, sides := range g.edges {
		out[id] = map[string]string{}
		for s, n := range sides {
			out[id][string(s)] = n
		}
	}
	return out
}

func opposite(s Side) Side {
	switch s {
	case Left:
		return Right
	case Right:
		return Left
	case Up:
		return Down
	case Down:
		return Up
	default:
		return s
	}
}
