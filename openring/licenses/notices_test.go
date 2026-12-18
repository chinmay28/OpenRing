package main

import (
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestCheckNamesWhatMayNotShip(t *testing.T) {
	ok := Component{Section: "s", Name: "ok", Version: "1", License: "MIT"}
	gpl := Component{Section: "s", Name: "gpl", Version: "1", License: "GPL-3.0-only"}
	bare := Component{Section: "s", Name: "bare", Version: "1", License: "MIT"}
	unknown := Component{Section: "s", Name: "mystery", Version: "1"}
	texts := map[string][]string{key(ok): {"MIT text"}, key(gpl): {"GPL text"}}
	var got []string
	for _, p := range Check([]Component{ok, gpl, bare, unknown}, texts) {
		got = append(got, p.Component.Name)
	}
	if want := []string{"gpl", "bare", "mystery"}; !reflect.DeepEqual(got, want) {
		t.Errorf("problems with %v, want %v", got, want)
	}
}

func TestLicenceTextsReadsOnlyLicenceFiles(t *testing.T) {
	dir := t.TempDir()
	for name, body := range map[string]string{
		"LICENSE-MIT": "mit", "LICENSE-APACHE": "apache", "README.md": "no", "COPYING": "copying",
	} {
		if err := os.WriteFile(filepath.Join(dir, name), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Mkdir(filepath.Join(dir, "LICENSES"), 0o755); err != nil {
		t.Fatal(err)
	}
	got := LicenceTexts(dir)
	if want := []string{"copying", "apache", "mit"}; !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
	if LicenceTexts(filepath.Join(dir, "missing")) != nil {
		t.Error("a missing directory has texts")
	}
}

func TestRenderCarriesEveryText(t *testing.T) {
	a := Component{Section: "Rust crates", Name: "serde", Version: "1.0.0", License: "MIT OR Apache-2.0"}
	b := Component{Section: "npm packages", Name: "react", Version: "18.3.1", License: "MIT"}
	out := Render("Copyright (c) open_oura\n", []Component{a, b}, map[string][]string{
		key(a): {"serde mit\n"}, key(b): {"react mit"},
	})
	for _, want := range []string{
		"GNU Affero General Public", "Copyright (c) open_oura", "Rust crates",
		"serde 1.0.0 — MIT OR Apache-2.0", "serde mit", "npm packages", "react 18.3.1 — MIT", "react mit",
	} {
		if !strings.Contains(out, want) {
			t.Errorf("notices lack %q", want)
		}
	}
}

func TestRenderWritesASharedTextOnce(t *testing.T) {
	a := Component{Section: "s", Name: "a", Version: "1", License: "Apache-2.0"}
	b := Component{Section: "s", Name: "b", Version: "2", License: "Apache-2.0"}
	apache := "Apache License\nVersion 2.0\n"
	out := Render("", []Component{a, b}, map[string][]string{key(a): {apache}, key(b): {apache + "\n"}})
	if n := strings.Count(out, "Apache License"); n != 1 {
		t.Errorf("the shared text appears %d times", n)
	}
	if !strings.Contains(out, "[The same licence text as a 1, above.]") {
		t.Error("the second package doesn't point at the first")
	}
}
