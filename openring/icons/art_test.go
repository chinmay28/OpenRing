package main

import (
	"image"
	"image/color"
	"image/draw"
	"testing"
)

// photo is a test artwork: a red centre on a blue backdrop.
func photo(w, h int) Art {
	img := image.NewNRGBA(image.Rect(0, 0, w, h))
	draw.Draw(img, img.Rect, image.NewUniform(color.NRGBA{0, 0, 200, 255}), image.Point{}, draw.Src)
	draw.Draw(img, image.Rect(w/4, h/4, 3*w/4, 3*h/4), image.NewUniform(color.NRGBA{200, 0, 0, 255}), image.Point{}, draw.Src)
	a, err := NewArt(img)
	if err != nil {
		panic(err)
	}
	return a
}

func TestTheEdgeColourIsTheBackdrop(t *testing.T) {
	if got, want := photo(200, 100).Edge(), (color.NRGBA{0, 0, 200, 255}); got != want {
		t.Fatalf("edge %v, want %v", got, want)
	}
}

func TestPlacedKeepsTheSubjectInTheMiddleAndTheBackdropOutside(t *testing.T) {
	img, err := photo(400, 400).Placed(108, 108, 0.5, 0.2)
	if err != nil {
		t.Fatal(err)
	}
	if img.Rect.Dx() != 108 || img.Rect.Dy() != 108 {
		t.Fatalf("size %v", img.Rect)
	}
	if c := img.NRGBAAt(54, 54); c.R < 190 || c.B > 10 {
		t.Errorf("centre %v, want the photo's red", c)
	}
	for _, p := range []image.Point{{0, 0}, {107, 107}, {54, 2}, {27, 54}} {
		if c := img.NRGBAAt(p.X, p.Y); c != (color.NRGBA{0, 0, 200, 255}) {
			t.Errorf("%v is %v, want the backdrop", p, c)
		}
	}
}

func TestPlacedRefusesNonsense(t *testing.T) {
	a := photo(40, 40)
	for _, c := range []struct {
		w, h int
		s, f float64
	}{{0, 10, 0.5, 0}, {10, 10, 0, 0}, {10, 10, 1.1, 0}, {10, 10, 0.5, 0.6}} {
		if _, err := a.Placed(c.w, c.h, c.s, c.f); err == nil {
			t.Errorf("%+v: no error", c)
		}
	}
}

func TestCoverCropsToTheCanvasAspect(t *testing.T) {
	// A 2:1 photo covering a square keeps the middle: red at the centre,
	// and the left and right backdrop cropped away to a quarter.
	img, err := photo(400, 200).Cover(100, 100)
	if err != nil {
		t.Fatal(err)
	}
	if img.Rect.Dx() != 100 || img.Rect.Dy() != 100 {
		t.Fatalf("size %v", img.Rect)
	}
	if c := img.NRGBAAt(2, 50); c.R < 190 {
		t.Errorf("left edge %v: the centre square of a 2:1 photo is all subject across its middle row", c)
	}
	if c := img.NRGBAAt(50, 2); c.B < 190 {
		t.Errorf("top %v, want the backdrop", c)
	}
}

func TestRampEasesFromEdgeToFull(t *testing.T) {
	if ramp(0, 100, 10) != 0 || ramp(50, 100, 10) != 1 || ramp(100, 100, 10) != 0 || ramp(3, 100, 0) != 1 {
		t.Fatal("ramp ends are wrong")
	}
	prev := 0.0
	for p := 0.0; p <= 10; p++ {
		r := ramp(p, 100, 10)
		if r < prev {
			t.Fatalf("ramp falls at %v", p)
		}
		prev = r
	}
}
