// Produce a deterministic sample of direct calls with unique local targets.
// Only parses source. Does not compile the workspace or load its dependencies.
package main

import (
	"encoding/json"
	"go/ast"
	"go/parser"
	"go/token"
	"math/rand"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
)

type point struct {
	File                 string
	Offset, Line, Column int
}
type call struct {
	At   point
	Name string
}

func main() {
	root, err := filepath.Abs(os.Args[1])
	if err != nil {
		panic(err)
	}
	m, err := os.ReadFile(filepath.Join(root, "go.mod"))
	if err != nil {
		panic(err)
	}
	module := strings.Fields(string(m))[1]
	defs := map[string][]point{}
	var calls []call
	filepath.WalkDir(root, func(p string, d os.DirEntry, e error) error {
		if e != nil {
			return nil
		}
		if d.IsDir() {
			if strings.HasPrefix(d.Name(), ".") || d.Name() == "vendor" {
				return filepath.SkipDir
			}
			return nil
		}
		if !strings.HasSuffix(p, ".go") || strings.HasSuffix(p, "_test.go") {
			return nil
		}
		fs := token.NewFileSet()
		f, e := parser.ParseFile(fs, p, nil, 0)
		if e != nil {
			return nil
		}
		loc := func(n *ast.Ident) point {
			t := fs.Position(n.Pos())
			return point{p, t.Offset, t.Line - 1, t.Column - 1}
		}
		aliases := map[string]string{}
		for _, i := range f.Imports {
			path, _ := strconv.Unquote(i.Path.Value)
			if !strings.HasPrefix(path, module+"/") {
				continue
			}
			a := filepath.Base(path)
			if i.Name != nil {
				a = i.Name.Name
			}
			aliases[a] = filepath.Join(root, strings.TrimPrefix(path, module+"/"))
		}
		for _, item := range f.Decls {
			if fn, ok := item.(*ast.FuncDecl); ok && fn.Recv == nil && fn.Name.IsExported() {
				k := filepath.Dir(p) + "#" + fn.Name.Name
				defs[k] = append(defs[k], loc(fn.Name))
			}
		}
		ast.Inspect(f, func(n ast.Node) bool {
			c, ok := n.(*ast.CallExpr)
			if !ok {
				return true
			}
			s, ok := c.Fun.(*ast.SelectorExpr)
			if !ok {
				return true
			}
			a, ok := s.X.(*ast.Ident)
			if !ok || a.Obj != nil || aliases[a.Name] == "" {
				return true
			}
			calls = append(calls, call{loc(s.Sel), aliases[a.Name] + "#" + s.Sel.Name})
			return true
		})
		return nil
	})
	sort.Slice(calls, func(i, j int) bool {
		return calls[i].At.File < calls[j].At.File || calls[i].At.File == calls[j].At.File && calls[i].At.Offset < calls[j].At.Offset
	})
	rand.New(rand.NewSource(77)).Shuffle(len(calls), func(i, j int) { calls[i], calls[j] = calls[j], calls[i] })
	seen := map[string]bool{}
	for _, c := range calls {
		if len(defs[c.Name]) != 1 || seen[c.Name] {
			continue
		}
		seen[c.Name] = true
		t := defs[c.Name][0]
		json.NewEncoder(os.Stdout).Encode([]any{c.At.File, c.At.Offset, t.File, t.Line, t.Column})
		if len(seen) >= 250 {
			break
		}
	}
}
