# How ohmic-capi works

The crate gives programs in C and C++ what the [Python package](../../docs/library/python.md) gives programs in Python. `ohmic-session` does the work, and for layouts `ohmic-report` with `ohmic-extract` and `ohmic-lvs`. The headers are in `include`:
`ohmic.h` in C99, and `ohmic.hpp`, which makes classes of C++20 from it.

It is the one crate of the workspace that may have `unsafe` code, because no safe Rust can read a pointer that comes from C. The owner approved it on 2026-12-31.

## Layers

| Module | Does | `unsafe` |
| --- | --- | --- |
| `exports` | The functions of `ohmic.h`: names, arguments, and which parts of the rest they call | Yes, to call `border` |
| `border` | Turns pointers into values of Rust, writes results through pointers, calls the functions for progress and rows, keeps the memory of records | Yes |
| `handles` | Knows which handles exist | No |
| `failure` | Status, text of the last error, catches panics | No |
| `records`, `trees` | The structs that results consist of, and how they are filled | No, they only make pointers |
| `rows` | Blocks of rows on their way to the thread of the caller | No |
| the others | Load, run, look up results | No, and `lib.rs` denies it there |

## Who owns what

- **A handle is a number, not an address.** `ohmic_circuit *` and the others look like pointers, so that a compiler of C tells them apart, but no code of Ohmic reads what they
  point to. `handles` has a table from these numbers to the objects. A number is never used twice. So null, a handle that was freed, one of another kind and a random number are errors
  with a message, and cannot touch memory. The price is one lookup for each call, which is why no function of the interface returns a single number of a waveform.
- **The caller frees** circuits, results, messages, stop handles, live analyses, specifications with all that they find, comparisons and extractions, each with its own function. Freeing null does nothing. Freeing twice does nothing but
  set the text of the last error.
- **Analyses, tables and the messages of results are parts.** They belong to their results, are not freed, and end with them. Asking twice gives the same handle.
- **Objects are counted** (`Arc`). A call holds what it works with. So a handle may be freed while another thread uses it in a call: the object goes when that call ends.
- **Records are memory of the library.** What a verification, a ranking, a fault report, a comparison or an extraction has found is a tree of structs, which C reads through pointers. So these pointers are addresses, unlike
  handles. The functions whose names end with `_data_of` check the handle once, and nothing checks what is read later: the tree goes with its owner. A function for each of about 150 members
  would be checked each time, but would be many functions for little. Arrays hold pointers to structs and not structs, so that these can grow.
- **Results own their data** and need neither the circuit nor its handle.
- **Texts and numbers that a function returns belong to the object that it was asked for**, and stay at their place until that is freed. Nothing in an object changes after it was
  made. What is computed on request, such as `v(a,b)` or `vdb(out)`, is added and kept, so that a pointer stays valid.
- **Everything that the caller passes is copied** before a function returns, except the pointers for the functions for progress and rows, which are only handed back during the call.

## Errors

Every function that can fail returns `ohmic_status`, and its results go through pointers at the end of the arguments. Handles among them are null after an error, with one
exception that the header names: after `OHMIC_SIMULATION` and `OHMIC_STOPPED`, a run still gives the results that there are. After a stop before the first analysis there are none. The same
holds for `OHMIC_STOPPED` with specifications, and for `OHMIC_FILE` if a raw file could not be written to its end. A limit that is missed and a layout that differs are answers and no errors.

`ohmic_error_text` has a sentence about the last error of the same thread. A call that works does not change it, as with `errno`. Mistakes in a netlist also come as messages with their
place. Functions that only look something up return null or 0 for a wrong handle or number, and set the text as well. Where 0 can also be the answer, `ohmic_error_clear` before the call tells the two apart.

A panic is a mistake in Ohmic. `failure::guard` is around each function and makes `OHMIC_INTERNAL` of it, so it never goes through a function of C. This needs the usual
`panic = "unwind"`. In a build with `panic = "abort"` the program ends instead, which is sound, too. The same holds for memory that runs out, which Rust cannot catch. The
[guide](../../docs/library/c.md#in-a-program-that-owns-the-process) lists what can still end the process.

## Threads

- Every function may be called from every thread. Circuits, results and messages do not change, so several threads can use them at once.
- A live analysis has one user at a time. A second one gets `OHMIC_BUSY` and does not wait.
- Loading and running happen on a thread of their own with 8 MiB of stack (`ohmic_session::STACK_BYTES`, as for the threads of a sweep), because netlists nest and the stack of the caller may be small: 512 KiB on macOS and iOS, with
  which `tests/process.rs` calls. Starting it costs about 20 microseconds. The caller waits. Meanwhile **its** thread
  calls the progress function and looks at the stop handle, 20 times each second. So a progress function needs no locks, and runs where the program expects it.
- Rows take the same way: the simulation puts blocks into a channel for two of them, and the waiting thread of the caller passes them on. So the function for rows, too, runs in the thread that called, which bindings of other
  languages need, such as those of [Go](../../docs/library/go.md). The simulation waits while the channel is full, so the memory has a limit. After a stop, blocks are taken from the channel and dropped, so that the simulation can reach its end.
- `threads` has the limit of `ohmic_limit_threads`, one number for the process. Work with a setting `jobs` asks it how many threads it may have. Layouts and live analyses take the threads that rayon has for
  the whole process, whose number cannot change once they run; so with a limit they get a pool for the time of the call.
- A stop takes effect inside of a simulation. Reading, extracting and comparing layouts only look for it between their steps, because `ohmic-extract` and `ohmic-lvs` cannot be cancelled.

## Versions

- `ohmic_abi_version` changes when a compiled program cannot use the library any more. `OHMIC_ABI_VERSION` is that of the header. New functions, new values of an enumeration, and new members at the end of structs that
  begin with their size or that Ohmic gives as records do not change it. It is 1 since the first version, as nothing of that was taken away.
- Structs that the caller fills and that may grow begin with their size. A library that knows more members takes the shorter struct and gives the rest their default. A struct that is longer
  than the library knows is an error, since something in it would be ignored.
- `ohmic_value`, `ohmic_axis` and `ohmic_point` stay as they are, as they come in arrays. Ohmic makes the memory of records and of `ohmic_rows`, so a library can give more members than an
  older program knows. That is why programs must not copy these structs, and why the header says so.
- Until 1.0, the interface may change with each version, as that of the crates. The file of the library has no number in its name.

## Why the `unsafe` code is sound

C cannot promise much, so each promise that is needed is in the header under "What cannot be checked". There are these kinds of `unsafe`:

| Kind | Checked | Promised by the caller |
| --- | --- | --- |
| Read a text | Not null, UTF-8 | It ends with a zero byte, and no thread changes it during the call |
| Read an array | Not null unless it is empty, aligned, its size fits into the address space | It has that many elements, and no thread changes it during the call |
| Read a struct with a size | Not null, aligned, the size is one that a version of Ohmic had | It has that many bytes, all set |
| Write a result | Not null, aligned | There is room for one value, and no other thread uses it during the call |
| Call the function for progress or rows | Not null | It has the type of `ohmic_progress_fn` or `ohmic_rows_fn`, returns, and throws nothing |
| Share a tree of records between threads | Every type in it is one of `records.rs` | Nobody writes to it, or reads it after its owner was freed |
| Export a name (`no_mangle`) | A test compares all names with the header; all begin with `ohmic_` | No other library has the same names |

- What is read is copied at once, so no reference to memory of the caller outlives the line that made it.
- Elements of arrays are numbers, pointers and structs of these. Every pattern of bits is a valid value of them, so a wrong number cannot be undefined behaviour. For the same reason
  enumerations and truth values are `int32_t` here, and not an `enum` or `bool` of Rust.
- An array of complex numbers has the real and the imaginary part side by side, which is the layout that C99 and C++ give to `double complex` and `std::complex<double>`.
- The pointers that go out come from `Arc<CStr>`, `Arc<[f64]>` and vectors that never change again, and are `const` in the header.
- Functions that take nothing but handles and numbers are safe functions of Rust. Those with other pointers are `unsafe fn`, and `unsafe_op_in_unsafe_fn` is an error, so each use has its own
  block with a comment `SAFETY`.

## Tests

- `tests/header.rs` reads the functions, structs and constants of `ohmic.h` and of `src/exports`, and compares names, arguments and types.
- `tests/interface.rs` and its neighbours call every function through the C interface, also with null, freed and wrong handles, and compare the bits of results with those of `ohmic-session`.
- `tests/specifications.rs`, `tests/layouts.rs` and `tests/rows.rs` compare every result with that of the crates for Rust, bit for bit, and the texts in `json` with the documents of `ohmic-report`. A test of `ohmic-cli` compares
  these with what the program writes.
- `tests/programs.rs` compiles the programs in `examples` with the compiler of the system, all warnings being errors, and runs them, on Linux also with the sanitizers for addresses and
  undefined behaviour. It also tries the CMake example and pkg-config. Without a compiler, CMake or pkg-config it says so and passes, unless `OHMIC_REQUIRE_CC` is set, as in CI on Linux.
- `tests/process.rs` calls with 512 KiB of stack and the deepest netlists, and counts the threads of every kind of work on Linux.
- `tools/check_apple_archive.py` reads the static libraries for Apple systems, also on Linux: their symbols, and that none of them could end the process, start another, or make or load code. `tools/test_apple.py` runs
  programs with them on macOS and in the simulator of iOS, in the job `apple` of CI.
- **What the sanitizers cannot see:** a handle that nobody freed, because the table still knows it, and races inside the library, because Rust would have to be compiled with the sanitizer for
  threads. Miri and valgrind have not been run.

## Decisions

- **No generator for the header**, such as cbindgen: it would be a new dependency, and a header is a document that people read.
- **No reduction of the checks in release builds.** A lookup takes less than a microsecond, and no loop over points needs one.
- **Left out**, though the Python package has it: value change dumps and the vectors of Verilog modules. Nobody has asked for them.
- **`ohmic-report` is a crate of its own**, because the command line and this crate have to write the same documents and compare layouts in the same steps.
- **One callback for rows**, and no function that waits for the next ones: the caller needs no second handle with a life of its own, and a stop is the answer of the function.
- **The code for requests, sweeps and messages resembles that of the Python package**, but does not share it, because there it works with objects of Python.
