package main

import (
	"fmt"
	"image"
	"path"
)

const (
	iconArt   = "art/icon.png"
	bannerArt = "art/banner.png"

	jpegQuality   = 86
	jpegTolerance = 1.0

	res = "android/app/src/main/res"

	// The adaptive icon: the ring's widest point (the near corners of the
	// band) lies half the artwork's width from its centre, so at 0.58 of the
	// 108dp canvas it stays inside the 72dp circle a launcher may crop to,
	// with a margin. The feather fades the photo's edge into the backdrop.
	iconScale   = 0.58
	iconFeather = 0.14
)

// densities are Android's buckets, as multiples of mdpi in quarters.
var densities = []struct {
	name  string
	scale int
}{{"mdpi", 4}, {"hdpi", 6}, {"xhdpi", 8}, {"xxhdpi", 12}, {"xxxhdpi", 16}}

type picture struct {
	path string
	draw func() (*image.NRGBA, error)
}

type textFile struct {
	path string
	data []byte
}

// images is every derived picture. Adding one is one more entry here.
func images(icon, banner Art) []picture {
	var out []picture
	for _, d := range densities {
		px := 108 * d.scale / 4
		out = append(out, picture{
			path.Join(res, "mipmap-"+d.name, "ic_launcher_foreground.png"),
			func() (*image.NRGBA, error) { return icon.Placed(px, px, iconScale, iconFeather) },
		})
	}
	return append(out,
		// The first screen's hero: the banner, full width on a phone.
		picture{path.Join(res, "drawable-nodpi", "hero.jpg"), func() (*image.NRGBA, error) { return banner.Cover(1080, 540) }},
		// The README's banner and the store listing's icon.
		picture{"art/readme-banner.jpg", func() (*image.NRGBA, error) { return banner.Cover(1200, 600) }},
		picture{"art/store-icon-512.png", func() (*image.NRGBA, error) { return icon.Cover(512, 512) }},
		// The web client's header mark and favicon.
		picture{"web/public/icon-192.png", func() (*image.NRGBA, error) { return icon.Cover(192, 192) }},
	)
}

// texts is the adaptive icon's XML: the foreground over the artwork's
// backdrop colour (a flat colour, so the launcher's parallax never shows a
// seam).
func texts(icon Art) []textFile {
	xml := []byte(`<?xml version="1.0" encoding="utf-8"?>
<!-- Generated from ` + iconArt + ` by icons/; edit that, not this. -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
`)
	e := icon.Edge()
	return []textFile{
		{path.Join(res, "mipmap-anydpi", "ic_launcher.xml"), xml},
		{path.Join(res, "values", "ic_launcher_background.xml"), fmt.Appendf(nil, `<?xml version="1.0" encoding="utf-8"?>
<!-- The icon artwork's backdrop. Generated from %s by icons/. -->
<resources>
    <color name="ic_launcher_background">#%02X%02X%02X</color>
</resources>
`, iconArt, e.R, e.G, e.B)},
	}
}
