//go:build ohmic_flags

package ohmic

// CGO_CFLAGS and CGO_LDFLAGS name the folder of ohmic.h and the library, without pkg-config.

// #cgo LDFLAGS: -lm
import "C"
