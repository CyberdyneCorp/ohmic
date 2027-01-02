package ohmic

// #include "ohmic.h"
//
// /* cgo drops const from the arguments of exported functions, but not from a type with a name. */
// typedef const ohmic_rows ohmic_go_rows;
//
// extern int32_t ohmicGoProgress(double done, void *user);
// extern int32_t ohmicGoRows(ohmic_go_rows *rows, void *user);
import "C"

import (
	"context"
	"errors"
	"runtime/cgo"
	"unsafe"
)

// watch is how one call of the library is followed and stopped.
//
// The library calls functions for progress and rows in the thread that called it. They must return in the ordinary
// way, but a function of the user can panic or end its goroutine. So with such a function the library runs in a
// goroutine of its own and sends its news to that of the user, where nothing of C is on the stack.
type watch struct {
	ctx context.Context
	// stop is nil if nothing can stop the call.
	stop    *C.ohmic_stop
	release func() bool
	// deliver gets the news in the goroutine of the user, and answers false to end the work. It is nil if nobody
	// wants any.
	deliver func(news) bool
	news    chan news
	left    chan struct{}
	handle  cgo.Handle
}

// news is either a block of rows, or how much is done.
type news struct {
	block *Block
	done  float64
}

// newWatch prepares a call. end has to follow.
func newWatch(ctx context.Context, deliver func(news) bool) (*watch, error) {
	w := &watch{ctx: ctx, deliver: deliver}
	if ctx.Done() == nil && deliver == nil {
		return w, nil
	}
	if err := call(func() C.ohmic_status { return C.ohmic_stop_new(&w.stop) }); err != nil {
		return nil, err
	}
	if ctx.Err() != nil {
		// At once, so that nothing begins.
		w.request()
	}
	w.release = context.AfterFunc(ctx, w.request)
	if deliver != nil {
		w.news, w.left = make(chan news), make(chan struct{})
		w.handle = cgo.NewHandle(w)
	}
	return w, nil
}

// progressOnly is for calls that have no rows.
func progressOnly(progress func(done float64)) func(news) bool {
	if progress == nil {
		return nil
	}
	return func(one news) bool { progress(one.done); return true }
}

func (w *watch) end() {
	if w.stop == nil {
		return
	}
	w.release()
	// A request that comes too late finds no handle, which is no harm.
	C.ohmic_stop_free(w.stop)
	if w.deliver != nil {
		w.handle.Delete()
	}
}

func (w *watch) request() { C.ohmic_stop_request(w.stop) }

// user is what the library hands back to the functions below. It is memory of C with the number of the handle.
func (w *watch) user(a *arena) unsafe.Pointer {
	if w.deliver == nil {
		return nil
	}
	cell := one[C.uintptr_t](a)
	*cell = C.uintptr_t(w.handle)
	return unsafe.Pointer(cell)
}

// progress is the function for the options of a call, or null.
func (w *watch) progress(isWanted bool) C.ohmic_progress_fn {
	if !isWanted {
		return nil
	}
	return C.ohmic_progress_fn(C.ohmicGoProgress)
}

// rows is the function for the rows, or null.
func (w *watch) rows(isWanted bool) C.ohmic_rows_fn {
	if !isWanted {
		return nil
	}
	return C.ohmic_rows_fn(C.ohmicGoRows)
}

// run calls the library and adds to its error why the context ended. keep takes what the library gave, before anything
// of the user can go wrong. It is not in do, as the library forgets the text of an error when it is asked for more.
func (w *watch) run(do func() C.ohmic_status, keep func()) error {
	var err error
	work := func() {
		err = call(do)
		keep()
	}
	if w.deliver == nil {
		work()
	} else {
		w.follow(work)
	}
	var failure *Error
	if errors.As(err, &failure) && failure.Kind == ErrStopped {
		failure.Cause = context.Cause(w.ctx)
	}
	return err
}

func (w *watch) follow(work func()) {
	finished := make(chan struct{})
	go func() {
		defer close(finished)
		work()
	}()
	// Also if deliver panics or ends the goroutine: the work must not go on with nobody to listen.
	defer func() {
		close(w.left)
		w.request()
		<-finished
	}()
	for {
		select {
		case one := <-w.news:
			if !w.deliver(one) {
				return
			}
		case <-finished:
			return
		}
	}
}

// tell waits until the user has the news. Any answer but 0 stops the work.
func (w *watch) tell(one news) C.int32_t {
	select {
	case w.news <- one:
		return 0
	case <-w.left:
		return 1
	}
}

func watchOf(user unsafe.Pointer) *watch {
	return cgo.Handle(*(*C.uintptr_t)(user)).Value().(*watch)
}

//export ohmicGoProgress
func ohmicGoProgress(done C.double, user unsafe.Pointer) C.int32_t {
	return watchOf(user).tell(news{done: float64(done)})
}

//export ohmicGoRows
func ohmicGoRows(rows *C.ohmic_go_rows, user unsafe.Pointer) C.int32_t {
	return watchOf(user).tell(news{block: newBlock((*C.ohmic_rows)(rows))})
}
