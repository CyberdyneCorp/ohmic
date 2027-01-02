//go:build ohmic_shared && !ohmic_flags

package ohmic

// The program looks for the library when it starts.

// #cgo pkg-config: ohmic
// #cgo LDFLAGS: -lm
import "C"
