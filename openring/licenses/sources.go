package main

import (
	"encoding/json"
	"fmt"
	"regexp"
	"sort"
	"strings"
)

// Component is one shipped third-party package.
type Component struct {
	Section string // "Rust crates", "npm packages", "Android libraries"
	Name    string
	Version string
	License string // an SPDX expression
	Dir     string // where its licence files are, if anywhere
}

// CargoShipped lists the crates the workspace's members link: normal
// dependencies, followed from the members, never dev- or build-only ones.
// Path crates (ours, and upstream's open_oura, MIT, in NOTICE) are left out.
// meta is `cargo metadata --format-version 1` output.
func CargoShipped(meta []byte) ([]Component, error) {
	var m struct {
		Packages []struct {
			ID           string  `json:"id"`
			Name         string  `json:"name"`
			Version      string  `json:"version"`
			License      string  `json:"license"`
			Source       *string `json:"source"`
			ManifestPath string  `json:"manifest_path"`
		} `json:"packages"`
		WorkspaceMembers []string `json:"workspace_members"`
		Resolve          *struct {
			Nodes []struct {
				ID   string `json:"id"`
				Deps []struct {
					Pkg      string `json:"pkg"`
					DepKinds []struct {
						Kind *string `json:"kind"`
					} `json:"dep_kinds"`
				} `json:"deps"`
			} `json:"nodes"`
		} `json:"resolve"`
	}
	if err := json.Unmarshal(meta, &m); err != nil {
		return nil, fmt.Errorf("cargo metadata: %w", err)
	}
	if m.Resolve == nil {
		return nil, fmt.Errorf("cargo metadata has no resolve graph (--no-deps?)")
	}
	normal := map[string][]string{}
	for _, n := range m.Resolve.Nodes {
		for _, d := range n.Deps {
			for _, k := range d.DepKinds {
				if k.Kind == nil {
					normal[n.ID] = append(normal[n.ID], d.Pkg)
					break
				}
			}
		}
	}
	seen := map[string]bool{}
	queue := append([]string(nil), m.WorkspaceMembers...)
	for len(queue) > 0 {
		id := queue[0]
		queue = queue[1:]
		if seen[id] {
			continue
		}
		seen[id] = true
		queue = append(queue, normal[id]...)
	}
	var out []Component
	for _, p := range m.Packages {
		if !seen[p.ID] || p.Source == nil {
			continue
		}
		out = append(out, Component{
			Section: "Rust crates", Name: p.Name, Version: p.Version, License: p.License,
			Dir: strings.TrimSuffix(strings.TrimSuffix(p.ManifestPath, "Cargo.toml"), "/"),
		})
	}
	sortComponents(out)
	return out, nil
}

// NpmShipped lists the production packages of a package-lock (v2/v3):
// everything not marked dev, which is what the bundle can contain.
func NpmShipped(lock []byte, nodeModulesRoot string) ([]Component, error) {
	var l struct {
		Packages map[string]struct {
			Version string `json:"version"`
			License string `json:"license"`
			Dev     bool   `json:"dev"`
			Link    bool   `json:"link"`
		} `json:"packages"`
	}
	if err := json.Unmarshal(lock, &l); err != nil {
		return nil, fmt.Errorf("package-lock: %w", err)
	}
	var out []Component
	for path, p := range l.Packages {
		i := strings.LastIndex(path, "node_modules/")
		if i < 0 || p.Dev || p.Link {
			continue
		}
		out = append(out, Component{
			Section: "npm packages", Name: path[i+len("node_modules/"):], Version: p.Version,
			License: p.License, Dir: nodeModulesRoot + "/" + path,
		})
	}
	sortComponents(out)
	return out, nil
}

var gradleDep = regexp.MustCompile(`(?m)^\s*(?:implementation|api)\("([^":]+):([^":]+):([^"]+)"\)`)

// GradleGroups are the licences of the Android shell's dependency groups:
// Gradle carries no licence metadata to read offline, so they are listed,
// and a dependency from a group not listed fails the check until someone
// looks. Transitive dependencies come from the same groups (Guava, which
// Health Connect's client ships, brings the annotation jars listed after it:
// `gradlew :app:dependencies --configuration releaseRuntimeClasspath`).
var GradleGroups = []struct{ Prefix, License, Name string }{
	{"androidx.", "Apache-2.0", "AndroidX (Android Jetpack)"},
	{"org.jetbrains.kotlin", "Apache-2.0", "Kotlin standard library"},
	{"org.jetbrains.kotlinx", "Apache-2.0", "Kotlin extensions"},
	{"com.squareup.", "Apache-2.0", "OkHttp and Okio"},
	{"com.google.guava", "Apache-2.0", "Guava"},
	{"com.google.code.findbugs", "Apache-2.0", "JSR 305 annotations"},
	{"com.google.errorprone", "Apache-2.0", "Error Prone annotations"},
	{"com.google.j2objc", "Apache-2.0", "J2ObjC annotations"},
	{"org.checkerframework", "MIT", "Checker Framework qualifiers"},
	{"org.jspecify", "Apache-2.0", "JSpecify annotations"},
}

// GradleShipped lists what build scripts link into the app (implementation
// and api, never test dependencies). An unknown group has no licence.
func GradleShipped(scripts ...string) []Component {
	var out []Component
	for _, s := range scripts {
		for _, m := range gradleDep.FindAllStringSubmatch(s, -1) {
			c := Component{Section: "Android libraries", Name: m[1] + ":" + m[2], Version: m[3]}
			for _, g := range GradleGroups {
				if strings.HasPrefix(m[1], g.Prefix) || m[1] == strings.TrimSuffix(g.Prefix, ".") {
					c.License = g.License
				}
			}
			out = append(out, c)
		}
	}
	sortComponents(out)
	return out
}

// Union merges two sorted lists, each component once.
func Union(a, b []Component) []Component {
	seen := map[string]bool{}
	var out []Component
	for _, c := range append(append([]Component(nil), a...), b...) {
		if !seen[key(c)] {
			seen[key(c)] = true
			out = append(out, c)
		}
	}
	sortComponents(out)
	return out
}

func sortComponents(cs []Component) {
	sort.Slice(cs, func(i, j int) bool {
		if cs[i].Name != cs[j].Name {
			return cs[i].Name < cs[j].Name
		}
		return cs[i].Version < cs[j].Version
	})
}
