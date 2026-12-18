// Command licenses keeps Open Ring dual-licensable (LICENSING.md): every
// dependency it ships must be permissive, and every build carries their
// notices.
//
//	go run -C licenses . check                        # fail on anything else
//	go run -C licenses . notices ../web/public/third-party-notices.txt
//
// It reads the engine's crates (`cargo metadata` for each shipped target,
// the desktop binary's features included), the web client's package-lock and node_modules, and
// the Android shell's build scripts. Run it from `openring/licenses`, or
// pass -root.
package main

import (
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
)

func main() {
	root := flag.String("root", "..", "the openring directory")
	flag.Parse()
	cmd := flag.Arg(0)
	if (cmd != "check" && cmd != "notices") || (cmd == "notices" && flag.NArg() != 2) {
		fmt.Fprintln(os.Stderr, "usage: licenses [-root dir] check | notices <file>")
		os.Exit(2)
	}
	cs, texts, notice, err := gather(*root)
	if err != nil {
		fmt.Fprintln(os.Stderr, "licenses:", err)
		os.Exit(1)
	}
	if problems := Check(cs, texts); len(problems) > 0 {
		for _, p := range problems {
			fmt.Fprintf(os.Stderr, "%s %s %s: %s\n", p.Component.Section, p.Component.Name, p.Component.Version, p.Why)
		}
		fmt.Fprintf(os.Stderr, "licenses: %d of %d components may not ship\n", len(problems), len(cs))
		os.Exit(1)
	}
	if cmd == "check" {
		fmt.Printf("licenses: all %d shipped components are permissive\n", len(cs))
		return
	}
	out := flag.Arg(1)
	if err := os.MkdirAll(filepath.Dir(out), 0o755); err != nil {
		fmt.Fprintln(os.Stderr, "licenses:", err)
		os.Exit(1)
	}
	if err := os.WriteFile(out, []byte(Render(notice, cs, texts)), 0o644); err != nil {
		fmt.Fprintln(os.Stderr, "licenses:", err)
		os.Exit(1)
	}
	fmt.Printf("licenses: notices for %d components in %s\n", len(cs), out)
}

// Targets are the platforms engines ship for: the APK's two, and the
// release's openring-linux-* (the desktop binary, with its ble feature).
var Targets = []string{
	"aarch64-linux-android", "x86_64-linux-android",
	"x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu",
}

func gather(root string) ([]Component, map[string][]string, string, error) {
	var crates []Component
	for _, target := range Targets {
		meta, err := exec.Command("cargo", "metadata", "--format-version", "1", "--features", "ble",
			"--filter-platform", target, "--manifest-path", filepath.Join(root, "Cargo.toml")).Output()
		if err != nil {
			return nil, nil, "", fmt.Errorf("cargo metadata for %s: %w", target, err)
		}
		shipped, err := CargoShipped(meta)
		if err != nil {
			return nil, nil, "", err
		}
		crates = Union(crates, shipped)
	}
	web := filepath.Join(root, "web")
	lock, err := os.ReadFile(filepath.Join(web, "package-lock.json"))
	if err != nil {
		return nil, nil, "", err
	}
	npm, err := NpmShipped(lock, web)
	if err != nil {
		return nil, nil, "", err
	}
	var scripts []string
	for _, p := range []string{"android/app/build.gradle.kts", "android/core/build.gradle.kts"} {
		b, err := os.ReadFile(filepath.Join(root, p))
		if err != nil {
			return nil, nil, "", err
		}
		scripts = append(scripts, string(b))
	}
	gradle := GradleShipped(scripts...)
	apache, err := os.ReadFile(filepath.Join(root, "licenses", "Apache-2.0.txt"))
	if err != nil {
		return nil, nil, "", err
	}
	notice, err := os.ReadFile(filepath.Join(root, "..", "NOTICE"))
	if err != nil {
		return nil, nil, "", err
	}

	all := append(append(crates, npm...), gradle...)
	texts := map[string][]string{}
	for _, c := range all {
		switch {
		case c.Dir != "":
			texts[key(c)] = LicenceTexts(c.Dir)
		}
		// A package that ships no licence file but may be taken under the
		// Apache licence is reproduced with its text: Apache-2.0 asks for the
		// licence itself, not a copyright line only the package could give.
		if len(texts[key(c)]) == 0 && Offers(c.License, "Apache-2.0") {
			texts[key(c)] = []string{string(apache)}
		}
	}
	return all, texts, string(notice), nil
}
