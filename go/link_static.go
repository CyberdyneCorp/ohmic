//go:build !ohmic_shared && !ohmic_flags

package ohmic

// The library becomes a part of the program. This is the default.

// #cgo pkg-config: ohmic-static
import "C"
