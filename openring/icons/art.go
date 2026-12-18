package main

import (
	"errors"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"math"
)

// Art is one piece of master artwork: a photograph that runs edge to edge on
// a dark backdrop. Unlike a flat plate, the backdrop is a gradient, so it
// cannot be extended by painting a colour up to the photo's edge. Placed
// instead fades the photo into its own average edge colour over a margin,
// which is invisible against the dark vignette the photos already have.
type Art struct {
	img  *image.NRGBA
	edge color.NRGBA
}

// edgeBand is the share of the shorter side, at each border, averaged into
// the edge colour.
const edgeBand = 0.03

// NewArt prepares master artwork.
func NewArt(src image.Image) (Art, error) {
	b := src.Bounds()
	if b.Dx() < 16 || b.Dy() < 16 {
		return Art{}, fmt.Errorf("artwork is %dx%d, too small", b.Dx(), b.Dy())
	}
	img := image.NewNRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	draw.Draw(img, img.Rect, src, b.Min, draw.Src)
	return Art{img: img, edge: edgeColour(img)}, nil
}

// Edge is the average colour of the artwork's border: the backdrop.
func (a Art) Edge() color.NRGBA { return a.edge }

// Size is the artwork's size in pixels.
func (a Art) Size() image.Point { return a.img.Rect.Size() }

// Scaled is the artwork at width×height (the aspect is the caller's to keep).
func (a Art) Scaled(width, height int) *image.NRGBA { return Resize(a.img, width, height) }

// Cover crops the artwork to the aspect of width×height, centred, and scales
// it to that size: the whole canvas is covered, with nothing letterboxed.
func (a Art) Cover(width, height int) (*image.NRGBA, error) {
	if width <= 0 || height <= 0 {
		return nil, errors.New("canvas must have a positive size")
	}
	s := a.Size()
	cw, ch := s.X, s.X*height/width
	if ch > s.Y {
		cw, ch = s.Y*width/height, s.Y
	}
	at := image.Pt((s.X-cw)/2, (s.Y-ch)/2)
	return Resize(a.img.SubImage(image.Rectangle{Min: at, Max: at.Add(image.Pt(cw, ch))}), width, height), nil
}

// Placed is a width×height canvas of the edge colour with the artwork
// centred on it, its longer side scale times the canvas's shorter side, its
// outer feather of that size faded into the backdrop. That is how a launcher
// icon keeps the subject inside the circle a launcher may crop it to.
func (a Art) Placed(width, height int, scale, feather float64) (*image.NRGBA, error) {
	if width <= 0 || height <= 0 {
		return nil, errors.New("canvas must have a positive size")
	}
	if scale <= 0 || scale > 1 {
		return nil, fmt.Errorf("scale %v is outside (0, 1]", scale)
	}
	if feather < 0 || feather > 0.5 {
		return nil, fmt.Errorf("feather %v is outside [0, 0.5]", feather)
	}
	s := a.Size()
	long := float64(min(width, height)) * scale
	k := long / float64(max(s.X, s.Y))
	w, h := max(1, int(math.Round(float64(s.X)*k))), max(1, int(math.Round(float64(s.Y)*k)))
	photo := Resize(a.img, w, h)

	canvas := image.NewNRGBA(image.Rect(0, 0, width, height))
	draw.Draw(canvas, canvas.Rect, image.NewUniform(a.edge), image.Point{}, draw.Src)
	ox, oy := (width-w)/2, (height-h)/2
	fw, fh := feather*float64(w), feather*float64(h)
	for y := range h {
		for x := range w {
			t := ramp(float64(x)+0.5, float64(w), fw) * ramp(float64(y)+0.5, float64(h), fh)
			i := photo.PixOffset(x, y)
			j := canvas.PixOffset(ox+x, oy+y)
			for c := range 3 {
				canvas.Pix[j+c] = lerp(canvas.Pix[j+c], photo.Pix[i+c], t)
			}
		}
	}
	return canvas, nil
}

// ramp is how much of the photo shows at position p along a side of length
// n with a feather f at each end: 0 at the edge, 1 past the feather, eased
// between so the join has no visible line.
func ramp(p, n, f float64) float64 {
	if f <= 0 {
		return 1
	}
	d := math.Min(p, n-p) / f
	if d >= 1 {
		return 1
	}
	return d * d * (3 - 2*d) // smoothstep
}

func edgeColour(img *image.NRGBA) color.NRGBA {
	s := img.Rect.Size()
	band := max(1, int(float64(min(s.X, s.Y))*edgeBand))
	var sum [3]float64
	n := 0.0
	for y := range s.Y {
		for x := range s.X {
			if x >= band && x < s.X-band && y >= band && y < s.Y-band {
				continue
			}
			i := img.PixOffset(x, y)
			for c := range sum {
				sum[c] += float64(img.Pix[i+c])
			}
			n++
		}
	}
	return color.NRGBA{clamp8(sum[0] / n), clamp8(sum[1] / n), clamp8(sum[2] / n), 255}
}

func lerp(from, to uint8, t float64) uint8 {
	return uint8(math.Round(float64(from) + (float64(to)-float64(from))*t))
}
