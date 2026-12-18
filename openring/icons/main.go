// Command icons derives every Open Ring image from the two pieces of master
// artwork in ../art: icon.png (the ring, square) and banner.png (the ring
// between two heartbeats, 2:1).
//
// The outputs are committed. Replace the artwork, run `go run ./icons` in
// openring/, commit what falls out, and never edit an output by hand. The
// test fails when a committed output no longer matches its artwork.
//
// Usage:
//
//	go run ./icons [-root DIR]          # write every output
//	go run ./icons [-root DIR] -check   # exit 1 if any output is stale
package main

import (
	"bytes"
	"errors"
	"flag"
	"fmt"
	"image"
	"image/draw"
	"image/jpeg"
	"image/png"
	"io/fs"
	"os"
	"path/filepath"
)

func main() {
	root := flag.String("root", ".", "the openring/ directory")
	check := flag.Bool("check", false, "report stale outputs instead of writing them")
	flag.Parse()
	if err := run(*root, *check); err != nil {
		fmt.Fprintln(os.Stderr, "icons:", err)
		os.Exit(1)
	}
}

func run(root string, check bool) error {
	files, err := plan(root)
	if err != nil {
		return err
	}
	if check {
		stale, err := staleFiles(root, files)
		if err != nil {
			return err
		}
		for _, f := range stale {
			fmt.Fprintln(os.Stderr, "stale:", f)
		}
		if len(stale) > 0 {
			return fmt.Errorf("%d image file(s) out of date: run go run ./icons", len(stale))
		}
		fmt.Println("images match the artwork")
		return nil
	}
	for _, f := range files {
		p := filepath.Join(root, f.path)
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			return err
		}
		if err := os.WriteFile(p, f.data, 0o644); err != nil {
			return err
		}
		fmt.Printf("%-64s %7.1f KB\n", f.path, float64(len(f.data))/1024)
	}
	return nil
}

// kind says how a committed output is compared with a fresh one.
type kind int

const (
	text      kind = iota // byte for byte
	pngImage              // pixel for pixel: the encoder's compression may change
	jpegImage             // within a small tolerance: the encoder may change
)

type output struct {
	path string
	data []byte
	kind kind
}

func loadArt(root, name string) (Art, error) {
	f, err := os.Open(filepath.Join(root, name))
	if err != nil {
		return Art{}, err
	}
	defer f.Close()
	img, err := png.Decode(f)
	if err != nil {
		return Art{}, fmt.Errorf("%s: %w", name, err)
	}
	return NewArt(img)
}

// plan renders every output without writing anything.
func plan(root string) ([]output, error) {
	icon, err := loadArt(root, iconArt)
	if err != nil {
		return nil, err
	}
	banner, err := loadArt(root, bannerArt)
	if err != nil {
		return nil, err
	}
	var out []output
	for _, img := range images(icon, banner) {
		pic, err := img.draw()
		if err != nil {
			return nil, fmt.Errorf("%s: %w", img.path, err)
		}
		var buf bytes.Buffer
		k := pngImage
		if filepath.Ext(img.path) == ".jpg" {
			k = jpegImage
			err = jpeg.Encode(&buf, pic, &jpeg.Options{Quality: jpegQuality})
		} else {
			err = (&png.Encoder{CompressionLevel: png.BestCompression}).Encode(&buf, pic)
		}
		if err != nil {
			return nil, err
		}
		out = append(out, output{img.path, buf.Bytes(), k})
	}
	for _, t := range texts(icon) {
		out = append(out, output{t.path, t.data, text})
	}
	return out, nil
}

// staleFiles lists the outputs whose committed file is missing or differs.
func staleFiles(root string, files []output) ([]string, error) {
	var stale []string
	for _, f := range files {
		have, err := os.ReadFile(filepath.Join(root, f.path))
		if errors.Is(err, fs.ErrNotExist) {
			stale = append(stale, f.path)
			continue
		}
		if err != nil {
			return nil, err
		}
		if !bytes.Equal(have, f.data) && !samePicture(have, f.data, f.kind) {
			stale = append(stale, f.path)
		}
	}
	return stale, nil
}

// samePicture reports whether two encoded images show the same picture:
// exactly for PNG, within jpegTolerance (mean per-channel difference) for
// JPEG. A file that will not decode is not the same picture.
func samePicture(have, want []byte, k kind) bool {
	if k == text {
		return false
	}
	h, _, err1 := image.Decode(bytes.NewReader(have))
	w, _, err2 := image.Decode(bytes.NewReader(want))
	if err1 != nil || err2 != nil {
		return false
	}
	hn, wn := toNRGBA(h), toNRGBA(w)
	if hn.Rect != wn.Rect {
		return false
	}
	if k == pngImage {
		return bytes.Equal(hn.Pix, wn.Pix)
	}
	var diff float64
	for i := range hn.Pix {
		d := float64(hn.Pix[i]) - float64(wn.Pix[i])
		diff += max(d, -d)
	}
	return diff/float64(len(hn.Pix)) <= jpegTolerance
}

func toNRGBA(img image.Image) *image.NRGBA {
	b := img.Bounds()
	out := image.NewNRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	draw.Draw(out, out.Rect, img, b.Min, draw.Src)
	return out
}
