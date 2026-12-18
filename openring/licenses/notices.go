package main

import (
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
)

// Problem is a component that may not ship as it is.
type Problem struct {
	Component Component
	Why       string
}

// Check applies the policy: an allowed licence, and (for crates and npm
// packages) a licence text to reproduce.
func Check(cs []Component, texts map[string][]string) []Problem {
	var out []Problem
	for _, c := range cs {
		ok, err := Permitted(c.License)
		switch {
		case err != nil:
			out = append(out, Problem{c, fmt.Sprintf("licence %q: %v", c.License, err)})
		case !ok:
			out = append(out, Problem{c, fmt.Sprintf("licence %q is not a permissive one", c.License)})
		case len(texts[key(c)]) == 0:
			out = append(out, Problem{c, "no licence text to reproduce"})
		}
	}
	return out
}

func key(c Component) string { return c.Section + "\x00" + c.Name + "\x00" + c.Version }

// licenceFile matches the files a package carries its licence in.
func licenceFile(name string) bool {
	n := strings.ToUpper(name)
	for _, p := range []string{"LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"} {
		if strings.HasPrefix(n, p) {
			return true
		}
	}
	return false
}

// LicenceTexts reads the licence files in dir, in name order.
func LicenceTexts(dir string) []string {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	var names []string
	for _, e := range entries {
		if !e.IsDir() && licenceFile(e.Name()) {
			names = append(names, e.Name())
		}
	}
	sort.Strings(names)
	var out []string
	for _, n := range names {
		if b, err := os.ReadFile(filepath.Join(dir, n)); err == nil {
			out = append(out, string(b))
		}
	}
	return out
}

// Render writes the notices file: the project's own terms, upstream's MIT
// notice, then every component with its licence texts, by section.
func Render(upstreamNotice string, cs []Component, texts map[string][]string) string {
	rule := strings.Repeat("=", 78)
	var b strings.Builder
	b.WriteString(`Open Ring — third-party software notices

Open Ring is free software, licensed under the GNU Affero General Public
License v3.0 (AGPL-3.0-only). Source: https://github.com/chinmay28/OpenRing
(The maintainer may also distribute builds under other terms: see
LICENSING.md in the source.)

It is built on open_oura, whose code is MIT-licensed, and includes the
third-party software listed below, each under its own licence, reproduced
as those licences require.

` + rule + "\nopen_oura\n" + rule + "\n\n")
	b.WriteString(strings.TrimRight(upstreamNotice, "\n") + "\n")
	section := ""
	// A text many packages share (the Apache licence, word for word) is
	// written once; later packages point back at the first.
	first := map[string]string{}
	for _, c := range cs {
		if c.Section != section {
			section = c.Section
			fmt.Fprintf(&b, "\n%s\n%s\n%s\n", rule, section, rule)
		}
		name := c.Name + " " + c.Version
		fmt.Fprintf(&b, "\n%s — %s\n%s\n", name, c.License, strings.Repeat("-", 78))
		for _, t := range texts[key(c)] {
			t = strings.TrimRight(t, "\n\t ")
			same := strings.Join(strings.Fields(t), " ") // reflowed copies are the same text
			if at, ok := first[same]; ok {
				fmt.Fprintf(&b, "[The same licence text as %s, above.]\n\n", at)
				continue
			}
			first[same] = name
			b.WriteString(t + "\n\n")
		}
	}
	return b.String()
}
