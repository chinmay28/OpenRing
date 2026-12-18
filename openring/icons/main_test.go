package main

import (
	"bytes"
	"image"
	"image/png"
	"os"
	"path/filepath"
	"testing"
)

// The committed images are what the artwork makes: change the artwork or
// the recipe, run `go run ./icons`, and commit the result.
func TestCommittedImagesMatchTheArtwork(t *testing.T) {
	files, err := plan("..")
	if err != nil {
		t.Fatal(err)
	}
	stale, err := staleFiles("..", files)
	if err != nil {
		t.Fatal(err)
	}
	if len(stale) > 0 {
		t.Fatalf("stale (run go run ./icons in openring/): %v", stale)
	}
}

func TestEveryOutputHasOneOwnerAndALegalAndroidName(t *testing.T) {
	files, err := plan("..")
	if err != nil {
		t.Fatal(err)
	}
	seen := map[string]bool{}
	for _, f := range files {
		if seen[f.path] {
			t.Errorf("%s written twice", f.path)
		}
		seen[f.path] = true
		// Android resource names: lower case, digits, underscores.
		if filepath.Dir(filepath.Dir(f.path)) == res {
			name := filepath.Base(f.path)
			name = name[:len(name)-len(filepath.Ext(name))]
			for _, c := range name {
				if !(c >= 'a' && c <= 'z' || c >= '0' && c <= '9' || c == '_') {
					t.Errorf("%s: %q is not a legal resource name", f.path, name)
					break
				}
			}
		}
	}
}

func TestLauncherLayersAre108dp(t *testing.T) {
	for _, d := range densities {
		p := filepath.Join("..", res, "mipmap-"+d.name, "ic_launcher_foreground.png")
		data, err := os.ReadFile(p)
		if err != nil {
			t.Fatal(err)
		}
		cfg, err := png.DecodeConfig(bytes.NewReader(data))
		if err != nil {
			t.Fatal(err)
		}
		if want := 108 * d.scale / 4; cfg.Width != want || cfg.Height != want {
			t.Errorf("%s is %dx%d, want %d", d.name, cfg.Width, cfg.Height, want)
		}
	}
}

func TestStaleness(t *testing.T) {
	dir := t.TempDir()
	var buf bytes.Buffer
	img := image.NewNRGBA(image.Rect(0, 0, 4, 4))
	if err := png.Encode(&buf, img); err != nil {
		t.Fatal(err)
	}
	other := image.NewNRGBA(image.Rect(0, 0, 4, 4))
	other.Pix[3] = 255
	var buf2 bytes.Buffer
	if err := png.Encode(&buf2, other); err != nil {
		t.Fatal(err)
	}
	files := []output{
		{"same.png", buf.Bytes(), pngImage},
		{"recompressed.png", buf.Bytes(), pngImage},
		{"changed.png", buf.Bytes(), pngImage},
		{"missing.png", buf.Bytes(), pngImage},
		{"a.xml", []byte("<a/>"), text},
	}
	var recompressed bytes.Buffer
	if err := (&png.Encoder{CompressionLevel: png.NoCompression}).Encode(&recompressed, img); err != nil {
		t.Fatal(err)
	}
	for name, data := range map[string][]byte{
		"same.png": buf.Bytes(), "recompressed.png": recompressed.Bytes(), "changed.png": buf2.Bytes(), "a.xml": []byte("<b/>"),
	} {
		if err := os.WriteFile(filepath.Join(dir, name), data, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	stale, err := staleFiles(dir, files)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"changed.png", "missing.png", "a.xml"}
	if len(stale) != len(want) {
		t.Fatalf("stale %v, want %v", stale, want)
	}
	for i := range want {
		if stale[i] != want[i] {
			t.Fatalf("stale %v, want %v", stale, want)
		}
	}
}
