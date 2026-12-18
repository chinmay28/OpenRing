package main

import "testing"

func TestPermitted(t *testing.T) {
	cases := []struct {
		expr string
		ok   bool
	}{
		{"MIT", true},
		{"MIT OR Apache-2.0", true},
		{"MIT/Apache-2.0", true},
		{"(MIT OR Apache-2.0) AND Unicode-3.0", true},
		{"Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT", true},
		{"MIT OR Apache-2.0 OR LGPL-2.1-or-later", true}, // the recipient picks MIT
		{"MIT AND BSD-3-Clause", true},
		{"GPL-3.0-only", false},
		{"MPL-2.0", false},
		{"MIT AND LGPL-2.1", false}, // both apply: the copyleft one too
		{"LGPL-2.1 WITH LLVM-exception", false},
		{"Apache-2.0 WITH Some-exception", false},
	}
	for _, c := range cases {
		ok, err := Permitted(c.expr)
		if err != nil || ok != c.ok {
			t.Errorf("Permitted(%q) = %v, %v; want %v", c.expr, ok, err, c.ok)
		}
	}
}

func TestPermittedRefusesWhatItCannotRead(t *testing.T) {
	for _, expr := range []string{"", "MIT OR", "(MIT", "MIT)", "AND MIT", "MIT WITH"} {
		if ok, err := Permitted(expr); err == nil || ok {
			t.Errorf("Permitted(%q) = %v, %v; want an error", expr, ok, err)
		}
	}
}

func TestOffers(t *testing.T) {
	if !Offers("MIT OR Apache-2.0", "Apache-2.0") || !Offers("Apache-2.0/MIT", "Apache-2.0") {
		t.Error("a dual licence doesn't offer its Apache side")
	}
	if Offers("MIT", "Apache-2.0") || Offers("(MIT OR Apache-2.0) AND Unicode-3.0", "Apache-2.0") {
		t.Error("Apache-2.0 alone offered where it isn't enough")
	}
}
