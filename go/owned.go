package ohmic

import (
	"errors"
	"runtime"
	"sync"
)

// owned is a handle of the library that is freed exactly once: by Close, or by the runtime if nobody can reach it
// any more.
//
// A handle looks like a pointer but is a number, which the library never uses twice. A wrong one gives an error.
// Its type is incomplete in C, so the garbage collector does not take it for an address.
type owned[H comparable] struct {
	mutex   sync.RWMutex
	handle  H
	release func(H)
	cleanup runtime.Cleanup
}

func own[H comparable](handle H, release func(H)) *owned[H] {
	o := &owned[H]{handle: handle, release: release}
	o.cleanup = runtime.AddCleanup(o, release, handle)
	return o
}

func (o *owned[H]) close() {
	o.mutex.Lock()
	defer o.mutex.Unlock()
	var none H
	if o.handle == none {
		return
	}
	o.cleanup.Stop()
	o.release(o.handle)
	o.handle = none
}

// read calls a function that looks at memory of C. Nobody can free it meanwhile.
func (o *owned[H]) read(look func(H) error) error {
	o.mutex.RLock()
	defer o.mutex.RUnlock()
	var none H
	if o.handle == none {
		return ErrClosed
	}
	return look(o.handle)
}

// work calls a function that may take long, and that gets no memory of C from this handle. It does not hold up
// close: the library itself keeps what a call works with.
func (o *owned[H]) work(do func(H) error) error {
	var handle H
	if err := o.read(func(present H) error { handle = present; return nil }); err != nil {
		return err
	}
	err := do(handle)
	runtime.KeepAlive(o)
	if err != nil && o.read(func(H) error { return nil }) != nil && errors.Is(err, ErrArgument) {
		// It was closed before the library looked at it.
		return ErrClosed
	}
	return err
}
