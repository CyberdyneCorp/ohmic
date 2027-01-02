package ohmic

// #include "ohmic.h"
import "C"

// Severity of a [Message].
type Severity int

// The severities.
const (
	SeverityWarning Severity = C.OHMIC_WARNING
	SeverityError   Severity = C.OHMIC_ERROR
)

func (s Severity) String() string {
	return name(map[Severity]string{SeverityWarning: "warning", SeverityError: "error"}, s)
}

// About says what a [Message] is about.
type About int

// What messages are about.
const (
	// AboutNetlist is the text of a netlist, at a place.
	AboutNetlist About = C.OHMIC_ABOUT_NETLIST
	// AboutResult is a result that is there all the same.
	AboutResult About = C.OHMIC_ABOUT_RESULT
	// AboutTest is a test in the circuit that has failed, such as an assertion in SystemVerilog.
	AboutTest About = C.OHMIC_ABOUT_TEST
	// AboutLayout is a layout, or the netlist of one.
	AboutLayout About = C.OHMIC_ABOUT_LAYOUT
	// AboutSchematic is the netlist that a layout is compared with.
	AboutSchematic About = C.OHMIC_ABOUT_SCHEMATIC
	// AboutRules is the rules of a process or of a comparison.
	AboutRules About = C.OHMIC_ABOUT_RULES
)

func (a About) String() string {
	return name(map[About]string{
		AboutNetlist: "netlist", AboutResult: "result", AboutTest: "test",
		AboutLayout: "layout", AboutSchematic: "schematic", AboutRules: "rules",
	}, a)
}

// name is the word for a value, also for one that only a later library knows.
func name[T comparable](names map[T]string, value T) string {
	if word, isKnown := names[value]; isKnown {
		return word
	}
	return "unknown"
}

// Position is a place in a layout, in micrometres.
type Position struct{ X, Y float64 }

// Message is an error or a warning.
type Message struct {
	Severity Severity
	About    About
	// Code stays the same between versions, such as "E0202". It is empty for messages about results.
	Code string
	// Text is the sentence, without code and place.
	Text string
	// Path is the file, or the name that you gave the text. It is empty if there is no place.
	Path string
	// Line and Column count from 1. They are 0 if there is no place.
	Line, Column int
	// Position is nil but for some messages about a layout.
	Position *Position
	// Help says how to correct it, or is empty.
	Help string
	// Full is all of this in one line, as compilers write it: "a.cir:3:12: error[E0202]: ..."
	Full string
}

func (m Message) String() string { return m.Full }

// takeMessages copies a list and frees it. Null is an empty list.
func takeMessages(list *C.ohmic_messages) ([]Message, error) {
	if list == nil {
		return nil, nil
	}
	defer C.ohmic_messages_free(list)
	return readMessages(list)
}

func readMessages(list *C.ohmic_messages) ([]Message, error) {
	return askAll(
		func() C.size_t { return C.ohmic_messages_count(list) },
		func(index C.size_t) (Message, error) { return ask(func() Message { return readMessage(list, index) }) },
	)
}

func readMessage(list *C.ohmic_messages, index C.size_t) Message {
	message := Message{
		Severity: Severity(C.ohmic_messages_severity(list, index)),
		About:    About(C.ohmic_messages_about(list, index)),
		Code:     C.GoString(C.ohmic_messages_code(list, index)),
		Text:     C.GoString(C.ohmic_messages_text(list, index)),
		Path:     C.GoString(C.ohmic_messages_path(list, index)),
		Line:     int(C.ohmic_messages_line(list, index)),
		Column:   int(C.ohmic_messages_column(list, index)),
		Help:     C.GoString(C.ohmic_messages_help(list, index)),
		Full:     C.GoString(C.ohmic_messages_full(list, index)),
	}
	var x, y C.double
	if C.ohmic_messages_position(list, index, &x, &y) == C.OHMIC_OK {
		message.Position = &Position{float64(x), float64(y)}
	} else {
		// Most messages have no position, which is no error here.
		C.ohmic_error_clear()
	}
	return message
}
