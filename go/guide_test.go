package ohmic

import (
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"testing"
)

var programs = regexp.MustCompile("(?s)\n```go\n(.*?)```\n\nIt prints:\n\n```text\n(.*?)```\n")

// The programs in the documentation are the files in examples, and print what the text says.
func TestTheGuideShowsTheExamples(t *testing.T) {
	folder := t.TempDir()
	build := exec.Command("go", "build", "-o", folder+string(filepath.Separator), "./examples/...")
	if output, err := build.CombinedOutput(); err != nil {
		t.Fatalf("%v\n%s", err, output)
	}
	var seen []string
	for _, page := range []string{"docs/library/go.md", "docs/tutorial/python.md"} {
		text := string(must[[]byte](t)(os.ReadFile(repository(t, page))))
		blocks := programs.FindAllStringSubmatch(text, -1)
		if all := regexp.MustCompile("(?m)^```go$").FindAllString(text, -1); len(all) != len(blocks) {
			t.Errorf("%s has %d programs, and %d of them say what they print", page, len(all), len(blocks))
		}
		for _, block := range blocks {
			name := exampleWith(t, block[1])
			if name == "" {
				t.Errorf("no file in examples has the program of %s that begins with %.80q", page, block[1])
				continue
			}
			seen = append(seen, name)
			// Some of them read other examples of the repository.
			command := exec.Command(filepath.Join(folder, name))
			command.Dir = ".."
			if printed := string(must[[]byte](t)(command.Output())); printed != block[2] {
				t.Errorf("%s prints\n%s and %s says\n%s", name, printed, page, block[2])
			}
		}
	}
	slices.Sort(seen)
	var names []string
	for _, entry := range must[[]os.DirEntry](t)(os.ReadDir("examples")) {
		names = append(names, entry.Name())
	}
	if !slices.Equal(seen, names) {
		t.Errorf("the pages show %v, and there are %v", seen, names)
	}
}

// exampleWith is the folder of an example with this text, or empty.
func exampleWith(t *testing.T, program string) string {
	t.Helper()
	for _, path := range must[[]string](t)(filepath.Glob("examples/*/main.go")) {
		if string(must[[]byte](t)(os.ReadFile(path))) == program {
			return filepath.Base(filepath.Dir(path))
		}
	}
	return ""
}
