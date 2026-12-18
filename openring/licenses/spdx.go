package main

import (
	"fmt"
	"strings"
)

// Allowed are the licences a shipped dependency may carry (SPDX ids):
// permissive ones only, so the maintainer can relicense what the project
// owns (LICENSING.md). Copyleft (GPL, LGPL, AGPL, MPL, EPL) is never here.
var Allowed = map[string]bool{
	"MIT": true, "ISC": true, "0BSD": true, "BSD-2-Clause": true, "BSD-3-Clause": true,
	"Apache-2.0": true, "Apache-2.0 WITH LLVM-exception": true,
	"Unlicense": true, "CC0-1.0": true, "Zlib": true, "BSL-1.0": true,
	"Unicode-3.0": true, "Unicode-DFS-2016": true, "CDLA-Permissive-2.0": true,
	"BlueOak-1.0.0": true,
}

// Permitted reports whether an SPDX expression is allowed: "A OR B" needs
// one allowed side (the recipient may choose it), "A AND B" needs both.
// Cargo's legacy "A/B" means "A OR B". A malformed expression is refused.
func Permitted(expr string) (bool, error) { return satisfied(expr, Allowed) }

// Offers reports whether expr may be taken under licence id alone, as
// "MIT OR Apache-2.0" may under Apache-2.0.
func Offers(expr, id string) bool {
	ok, err := satisfied(expr, map[string]bool{id: true})
	return err == nil && ok
}

func satisfied(expr string, allowed map[string]bool) (bool, error) {
	p := &parser{toks: tokenize(strings.ReplaceAll(expr, "/", " OR ")), allowed: allowed}
	if len(p.toks) == 0 {
		return false, fmt.Errorf("no licence")
	}
	ok, err := p.or()
	if err != nil {
		return false, err
	}
	if p.i != len(p.toks) {
		return false, fmt.Errorf("unexpected %q in %q", p.toks[p.i], expr)
	}
	return ok, nil
}

func tokenize(s string) []string {
	s = strings.NewReplacer("(", " ( ", ")", " ) ").Replace(s)
	return strings.Fields(s)
}

type parser struct {
	toks    []string
	i       int
	allowed map[string]bool
}

func (p *parser) peek(word string) bool {
	return p.i < len(p.toks) && strings.EqualFold(p.toks[p.i], word)
}

func (p *parser) or() (bool, error) {
	ok, err := p.and()
	for err == nil && p.peek("OR") {
		p.i++
		var r bool
		r, err = p.and()
		ok = ok || r
	}
	return ok, err
}

func (p *parser) and() (bool, error) {
	ok, err := p.atom()
	for err == nil && p.peek("AND") {
		p.i++
		var r bool
		r, err = p.atom()
		ok = ok && r
	}
	return ok, err
}

func (p *parser) atom() (bool, error) {
	if p.i >= len(p.toks) {
		return false, fmt.Errorf("expression ends early")
	}
	t := p.toks[p.i]
	p.i++
	switch {
	case t == "(":
		ok, err := p.or()
		if err != nil {
			return false, err
		}
		if !p.peek(")") {
			return false, fmt.Errorf("missing )")
		}
		p.i++
		return ok, nil
	case t == ")" || strings.EqualFold(t, "OR") || strings.EqualFold(t, "AND") || strings.EqualFold(t, "WITH"):
		return false, fmt.Errorf("unexpected %q", t)
	}
	id := t
	if p.peek("WITH") {
		if p.i+1 >= len(p.toks) {
			return false, fmt.Errorf("WITH needs an exception")
		}
		id = t + " WITH " + p.toks[p.i+1]
		p.i += 2
	}
	return p.allowed[id], nil
}
