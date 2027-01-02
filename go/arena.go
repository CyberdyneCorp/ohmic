package ohmic

// #include <stdlib.h>
import "C"

import (
	"strings"
	"unsafe"
)

// arena is memory of C for the arguments of one call. Structs there can point to each other, which the rules of
// cgo forbid for memory of Go.
type arena struct {
	blocks []unsafe.Pointer
	// err is the first argument that cannot be passed.
	err error
}

func (a *arena) free() {
	for _, block := range a.blocks {
		C.free(block)
	}
	a.blocks = nil
}

// allocate makes room for values that are all zero.
func allocate[T any](a *arena, count int) []T {
	if count == 0 {
		return nil
	}
	var zero T
	// C.malloc ends the program if there is no memory.
	block := C.malloc(C.size_t(count) * C.size_t(unsafe.Sizeof(zero)))
	a.blocks = append(a.blocks, block)
	values := unsafe.Slice((*T)(block), count)
	clear(values)
	return values
}

// one makes room for one value that is zero.
func one[T any](a *arena) *T {
	return &allocate[T](a, 1)[0]
}

// array copies a slice. The pointer is nil without elements.
func array[From, To any](a *arena, from []From, convert func(From) To) (*To, C.size_t) {
	to := allocate[To](a, len(from))
	for index, value := range from {
		to[index] = convert(value)
	}
	return unsafe.SliceData(to), C.size_t(len(from))
}

func (a *arena) text(text string) *C.char {
	if strings.IndexByte(text, 0) >= 0 && a.err == nil {
		a.err = argumentError("the text %.40q has a zero byte", text)
	}
	copied := C.CString(text)
	a.blocks = append(a.blocks, unsafe.Pointer(copied))
	return copied
}

// optional is nil for an empty text.
func (a *arena) optional(text string) *C.char {
	if text == "" {
		return nil
	}
	return a.text(text)
}

func (a *arena) texts(texts []string) (**C.char, C.size_t) {
	return array(a, texts, a.text)
}

func (a *arena) numbers(numbers []float64) (*C.double, C.size_t) {
	return array(a, numbers, func(number float64) C.double { return C.double(number) })
}

// count is for numbers that cannot be negative.
func (a *arena) count(what string, count int) C.size_t {
	if count < 0 && a.err == nil {
		a.err = argumentError("%s cannot be negative, but this is %d", what, count)
	}
	return C.size_t(max(count, 0))
}
