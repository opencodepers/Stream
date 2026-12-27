# HScript

HScript is Houdini's text command language. Stream runs the same Rust HScript
engine from the command line and from the in-app **Console** pane. The engine
lives in `src/hscript.rs` and has no desktop-only dependencies, so it is part
of the browser (wasm) build too.

## Command line

```sh
stream hscript -c "echo hello; frame 24; opset /obj/grid Rows 24"
stream hscript script.hscript
stream hscript --scene scene.json --save out.json script.hscript
stream hscript --scene scene.json -c "opset /obj/box1 Size 2 2 2" --save out.json
stream hscript --frame 12 -c "echo \$F"
stream hscript            # interactive prompt when stdin is a terminal
stream hscript - < script.hscript
```

| Argument | Meaning |
| --- | --- |
| `-c "commands"` | Run commands from the argument. |
| `<script.hscript>` | Run a script file. |
| `-` | Read commands from standard input. |
| `--scene <path>` | Open a Stream scene JSON before the script runs. |
| `--save <out.json>` | Write the scene JSON after the script runs, including `opset` and `frame` changes. |
| `--frame <n>` | Start at this frame instead of the scene playback frame. |
| `-h`, `--help` | Print usage. |

With no script or `-c`, the CLI reads commands from standard input; at a
terminal it prompts with `hscript> ` and `......> ` for open blocks.

Exit status is `0` when no error was recorded. Unknown commands and bad
expressions print `source: line N: message` to standard error and set exit
status `1`; the script keeps going, like Houdini's textport. `exit [code]`
stops the script at once with that code (a non-zero code wins over errors
already recorded; errors always make the final status non-zero).

## In-app Console pane

Open the **+** menu on any pane and pick **Console**, or use the Console tab
in the default workspace. The pane shows the current operator and frame in its
toolbar, a scrollable transcript, and a one-line input at the bottom.

- Type a command and press **Enter**. **Up** and **Down** walk the history.
- Variables, functions, the working operator and the frame persist between
  lines, so the console is one long interactive HScript session.
- `frame`/`faketime` move the app timeline. `opset` writes the parameter,
  re-cooks the graph and marks the app scene as changed so undo works.
- Errors appear in red with line numbers and in the status bar; the session
  stays usable.
- The pane type is saved in layouts as `Console`.
- Multi-line blocks and file scripts run through `source`:
  `source examples/hscript/demo.hscript`.

The demo example opens the Console pane in the docs shot
(`docs/shots/hscript/1440x900.png` and `1280x800.png`).

## Commands

| Command | What it does |
| --- | --- |
| `opcd [path \| -]` | Change the working operator (`/obj` when omitted, previous with `-`). Aliases: `opcf`, `cd`. Prints an error when the path does not exist. |
| `ls [-f] [-l] [path]` | List the direct child operators of the working operator or `path`, separated by spaces. `-f` prints full paths, `-l` prints long lines. Alias: `opls`. |
| `opexist <path>` | Print `1` when the operator exists, `0` when not. |
| `opset <op> <param> <value...>` | Write a node parameter and re-cook the graph. Accepts `opset /obj/grid Rows 24`, `opset /obj/grid/Rows 24`, and `opset /obj/grid/Size 16 10`. The value type follows the parameter: int, float, bool, vector (two or three numbers) or text. Aliases: `opparm`. |
| `set name = value` | Set an HScript variable. `set -g` is accepted; `set -u name` removes a variable; `set` lists variables; `set -s` prints `set name = "value"` lines. As a convenience `set /obj/grid Rows 24` and `set /obj/grid/Rows 24` call `opset`. |
| `setenv name = value` | Set an environment-style variable (stored in the session). `-l`/no arguments list them, `-u name` removes one, `-s` prints `set` lines. |
| `exread [-v] file...` | Load user expression functions from one or more files. With `-v` each definition is echoed. |
| `echo [-n] [text...]` | Print text with a newline; `-n` omits the newline. Quoted arguments keep their spaces. |
| `frame [n]` | Print the current frame, or set it. Setting moves the graph frame, the timeline in the app, and the saved playback frame. Aliases: `faketime`, `fcur`, `setframe`. |
| `source [-q] [-v] file [args...]` | Run another script. Relative paths resolve from the current script's folder, then the working folder, then `$HIP`. Sets `$arg0`, `$arg1`... and `$argc` for the child, restores them afterwards, and shares variables, functions, working operator and frame with the caller. |
| `exit [code]` | Stop the current script cleanly, including inside `foreach`, with `code` (default `0`, or `1` when errors were recorded). |
| `break`, `continue` | Leave or continue the enclosing `foreach`. |
| `pwd` | Print the working operator. |
| `help` | Print a short command list. |
| `exls` | List loaded expression function names. |

Unknown commands produce `unknown command 'name'` at the command's line
number and execution continues with the next line.

### Quoting, comments, variables and backticks

- `#` starts a comment outside quotes and backticks. `;` separates commands on
  one line.
- Single quotes are literal: `'$F `1+1`'` stays as written.
- Double quotes expand `$VAR` and `` `expr` ``; unquoted words expand too.
- Backticks evaluate an expression and insert its result. In a command line
  the expansion happens before the command runs; in an expression it happens
  before parsing, with higher priority than double quotes.
- Variable forms: `$name`, `${name}`, and modifiers after `:` inside braces:
  `u` upper case, `l` lower case, `t` tail, `h` head, `e` extension, `r` root
  without extension, and `s/from/to/` substitution. `:g` applies the next
  modifier word by word. `$F4` and `$FF3` zero-pad the frame to that width.
- Unknown variables expand to an empty string, like Houdini.

### Built-in variables

| Variable | Value |
| --- | --- |
| `$F` | Current frame, rounded to an integer. |
| `$FF` | Current frame as a float. |
| `$T` | Time in seconds: `(frame - 1) / $FPS`. |
| `$FPS` | Playback frames per second. |
| `$FSTART`, `$FEND`, `$NFRAMES` | Playback range start, end and frame count. Also `$RFSTART`, `$RFEND`. |
| `$HIP`, `$JOB`, `$HIPFILE`, `$HIPNAME` | The scene or script folder (`$HIP`), its full path and file stem. |
| `$HOME` | User home folder. |
| `$OS`, `$CH` | Name or full path of the working operator. |
| `$PI`, `$E` | Mathematical constants. |
| `$status` | Status of the last command (0 success, 1 error, or an `exit` code). |
| `$argc`, `$arg0`, `$arg1`... | Arguments of the current `source` script. |

## Expressions

Expressions are used in backticks, in `if` conditions, in `foreach` lists, in
`frame`/`exit` arguments and in user functions.

- Numbers (integer, decimal, exponent), single- and double-quoted strings,
  `$variables`, function calls, parentheses.
- Unary `!`, `-`, `+`.
- Arithmetic `+ - * / %`, power `**` and `^` (right associative).
- Comparisons `== != < <= > >=` (numeric when both sides look numeric, text
  otherwise), logical `&& ||` with short-circuit, and `cond ? a : b`.
- Arithmetic with a non-numeric string, division by zero, unknown functions,
  unknown identifiers and malformed tokens are errors with the line number.
  For example `` `1 / 0` `` reports `bad expression: division by zero`.

### Expression functions

`ch("op/parm")` (or `ch("parm")` for a parameter on the working operator)
reads a parameter; an optional second argument is a default. `chi` rounds to
an integer. `opexist(path)`, `opfullpath(path)`, `opdigits(text)` and
`run("commands")` (also `execute`) run operators and commands.

Math: `abs ceil floor round int float frac sqrt exp log log10 sin cos tan asin
acos atan atan2 pow min max clamp fit fit01 rand`.
Strings: `len strlen toupper tolower strip itoa atof atoi substr sprintf if`.
`if(cond, a, b)` returns one of two values.

### User functions: `exread`

```hscript
# funcs.hscript
double(x) = x * 2
func add(a, b) = a + b
float clamp01(float x) { return min(max(x, 0), 1); }
```

```hscript
exread examples/hscript/funcs.hscript
echo `double(4)` `add(2, 3)` `clamp01(1.5)`
```

`name(args) = expression`, `func name(args) = expression`, `def name(args) =
expression`, and C-like `type name(type args) { return expression; }` are all
accepted. Parameters are available as bare names or `$names` inside the body.
The last definition with a name wins; built-in functions are used when no
user function has that name. Bad definition lines report
`file: line N: exread: message`.

## Control flow

```hscript
if (`opexist("/obj/grid")`) then
  echo "found grid"
else if (`opexist("/obj/box1")`) then
  echo "found box"
else
  echo "nothing"
endif

foreach name (`run("ls")`)
  echo "operator: $name"
  if ($name == "grid") then
    break
  endif
end
```

- `if` conditions are expressions in parentheses; `then` is optional. Blocks
  end with `endif` and may have `else if` / `elseif` branches and an `else`.
- `foreach var (list) ... end` accepts space-separated values, variables and
  backtick expressions; `endforeach` is accepted for `end`.
- A single-line form is accepted too: `if (cond) command` and
  `foreach n (a b) command`. Statements with `then` must be on separate lines
  like Houdini.
- Missing `endif` or `end`, a stray `else`/`endif`/`end`, and bad expressions
  are line-numbered errors. A missing terminator is reported on the opening
  line and the body still runs; the script keeps going.
- The loop variable keeps its last value after the loop.

## Errors

Every diagnostic has the form:

```
test.hscript: line 2: unknown command 'bogus'
<console>: line 1: bad expression: division by zero
funcs.hscript: line 4: exread: expected name(args) = expression
```

- Syntax and runtime errors in a script are recorded and execution continues
  (the rest of the line is skipped).
- `if`/`foreach` bodies stop when `exit` runs, and `break`/`continue` unwind
  only the current loop.
- Runaway scripts stop after 200,000 commands with an error, so a bad loop
  cannot hang the CLI, the app or the browser tab.
- `source` and `exread` errors name the file and line; missing files report
  `could not read` at the command's line.
- The CLI prints errors to standard error and returns a non-zero exit code;
  the Console shows them in red and in the status bar without stopping the
  session.

## Desktop and browser

The engine is shared: `stream hscript`, the Console pane and the wasm build
compile the same `src/hscript.rs`. In the browser, the Console runs every
command that does not need a local file. `source` and `exread` resolve the
bundled examples (`examples/hscript/demo.hscript` and
`examples/hscript/funcs.hscript`) from inside the wasm binary; arbitrary local
files and `--scene`/`--save` are desktop CLI features. `docs/PARITY.md` tracks
the scope and `tests/hscript.rs` plus the `hscript::tests` unit tests prove the
CLI and engine behaviour.

## Rough edges and differences from Houdini

- This is a working subset of HScript, not every Houdini textport command.
  `opset`/`opparm` write parameters directly (Houdini's `opset` changes
  operator flags; `opparm` is the parameter command).
- Vectors use two or three numbers; two-number vectors map to X and Z for
  two-component parameters such as Grid Size.
- `set -l` local scoping is not modelled: variables are shared across sourced
  scripts and restored `$arg` variables only.
- `source` shares the frame and working operator with the caller, and an
  `exit` in a sourced script ends that script only.
- User functions are single-expression; there are no local statements,
  arrays or dictionaries.
- Expression strings are byte/Unicode text; there are no Houdini arrays,
  matrices or attribute references in HScript expressions.
- `foreach` lists split on whitespace and quotes; there is no range syntax.
- Shell environment variables are not imported; `$HOME`, `$HIP` and `$JOB`
  are built in and `setenv` variables live in the session.
