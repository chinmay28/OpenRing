package main

import (
	"reflect"
	"testing"
)

const metadata = `{
  "packages": [
    {"id": "app", "name": "app", "version": "0.1.0", "license": "AGPL-3.0-only", "source": null, "manifest_path": "/w/app/Cargo.toml"},
    {"id": "up", "name": "oura-link", "version": "0.1.0", "license": "MIT", "source": null, "manifest_path": "/w/up/Cargo.toml"},
    {"id": "serde", "name": "serde", "version": "1.0.0", "license": "MIT OR Apache-2.0", "source": "registry", "manifest_path": "/r/serde/Cargo.toml"},
    {"id": "deep", "name": "deep", "version": "2.0.0", "license": "MIT", "source": "registry", "manifest_path": "/r/deep/Cargo.toml"},
    {"id": "tempfile", "name": "tempfile", "version": "3.0.0", "license": "MIT", "source": "registry", "manifest_path": "/r/tempfile/Cargo.toml"},
    {"id": "cc", "name": "cc", "version": "1.0.0", "license": "MIT", "source": "registry", "manifest_path": "/r/cc/Cargo.toml"}
  ],
  "workspace_members": ["app"],
  "resolve": {"nodes": [
    {"id": "app", "deps": [
      {"pkg": "up", "dep_kinds": [{"kind": null}]},
      {"pkg": "serde", "dep_kinds": [{"kind": null}]},
      {"pkg": "tempfile", "dep_kinds": [{"kind": "dev"}]},
      {"pkg": "cc", "dep_kinds": [{"kind": "build"}]}
    ]},
    {"id": "up", "deps": [{"pkg": "deep", "dep_kinds": [{"kind": null}]}]},
    {"id": "tempfile", "deps": [{"pkg": "serde", "dep_kinds": [{"kind": null}]}]}
  ]}
}`

func TestCargoShippedFollowsNormalDependenciesOnly(t *testing.T) {
	got, err := CargoShipped([]byte(metadata))
	if err != nil {
		t.Fatal(err)
	}
	want := []Component{
		{Section: "Rust crates", Name: "deep", Version: "2.0.0", License: "MIT", Dir: "/r/deep"},
		{Section: "Rust crates", Name: "serde", Version: "1.0.0", License: "MIT OR Apache-2.0", Dir: "/r/serde"},
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %+v\nwant %+v", got, want)
	}
}

func TestCargoShippedNeedsTheResolveGraph(t *testing.T) {
	if _, err := CargoShipped([]byte(`{"packages": [], "workspace_members": []}`)); err == nil {
		t.Error("a --no-deps metadata was accepted")
	}
}

func TestNpmShippedLeavesOutDevAndWorkspaces(t *testing.T) {
	lock := `{"packages": {
	  "": {"name": "web"},
	  "node_modules/react": {"version": "18.3.1", "license": "MIT"},
	  "node_modules/a/node_modules/b": {"version": "1.0.0", "license": "ISC"},
	  "node_modules/vitest": {"version": "4.0.0", "license": "MIT", "dev": true},
	  "node_modules/ws-link": {"link": true}
	}}`
	got, err := NpmShipped([]byte(lock), "/web")
	if err != nil {
		t.Fatal(err)
	}
	want := []Component{
		{Section: "npm packages", Name: "b", Version: "1.0.0", License: "ISC", Dir: "/web/node_modules/a/node_modules/b"},
		{Section: "npm packages", Name: "react", Version: "18.3.1", License: "MIT", Dir: "/web/node_modules/react"},
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %+v\nwant %+v", got, want)
	}
}

func TestGradleShippedKnowsItsGroups(t *testing.T) {
	app := `dependencies {
    implementation(project(":core"))
    implementation("androidx.core:core-ktx:1.16.0")
    testImplementation("junit:junit:4.13.2")
}`
	core := `    api("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("org.example:mystery:1.0")`
	got := GradleShipped(app, core)
	want := []Component{
		{Section: "Android libraries", Name: "androidx.core:core-ktx", Version: "1.16.0", License: "Apache-2.0"},
		{Section: "Android libraries", Name: "com.squareup.okhttp3:okhttp", Version: "4.12.0", License: "Apache-2.0"},
		{Section: "Android libraries", Name: "org.example:mystery", Version: "1.0"},
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %+v\nwant %+v", got, want)
	}
}

func TestUnionKeepsEachComponentOnce(t *testing.T) {
	a := []Component{{Name: "a", Version: "1"}, {Name: "c", Version: "1"}}
	b := []Component{{Name: "b", Version: "1"}, {Name: "c", Version: "1"}, {Name: "c", Version: "2"}}
	got := Union(a, b)
	want := []Component{{Name: "a", Version: "1"}, {Name: "b", Version: "1"}, {Name: "c", Version: "1"}, {Name: "c", Version: "2"}}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %+v, want %+v", got, want)
	}
}
