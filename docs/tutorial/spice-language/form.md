# The form of a netlist

SPICE was written for punched cards: one statement on each, in a stack. A netlist still looks like that. After this
lesson you know which line means what, how names and numbers are read, and which mistakes give no message.

## A netlist and its lines

```spice deck
A divider, written in many ways
* A line with a star is a comment.
Vbat  TOP 0     dc 9        ; and so is the rest of this one
R1    top mid
+     2k
r2    Mid gnd   {4k/2}      $ another way to write a comment

.op
.print op v(mid) i(vbat)
.end
```

| Line | Is |
| --- | --- |
| The first one | The **title**. Always, whatever it says |
| Begins with a letter | An **element**, a part of the circuit |
| Begins with a dot | A **statement** to the simulator |
| Begins with `*` | A **comment** |
| Begins with `+` | More of the line above |
| Empty | Nothing |
| `.end` | The end. What follows is not read |

`v(mid)` is 4.50 V<!-- = op v(mid) -->, from two resistors of 2 kΩ. The rules at work:

- **Upper and lower case are the same.** `TOP` and `top` are one node, `r2` could be `R2`.
- **Spaces** separate, and it does not matter how many. Commas and round brackets often separate too: `V1 (a, 0) 9`.
- **Order** does not matter between the title and `.end`. A statement may use a value or a model that is defined far
  below.
- `gnd` is the node `0`.

## The title takes the first line

Forget the title, and the first element is gone:

```spice deck
Vbat top 0 9
R1 top mid 2k
R2 mid 0   2k
.op
.end
```

`v(mid)` is 0 V<!-- = op v(mid) -->. The battery has become the title, and there is no message, since resistors
without a source are a valid circuit. When everything is zero, look at the first line.

## Nodes

A node is a name for a place where parts meet. Letters, digits and most signs are allowed: `out`, `7`, `net_12`,
`vdd!`. Three things to know:

- **Node `0` is ground**, and all voltages are counted from it. Every netlist needs it.
- **Numbers are names.** `1` and `01` are two different nodes, and only `0` is ground: `00` is not.
- **Two spellings are two nodes.** Write `net12` in one line and `net_12` in another, and the circuit is open at that
  place. There is no message.

A node needs a way to ground for direct current, too. Without one, its voltage is not certain, and [lesson
13](../trouble.md#parts-that-float) of Learn SPICE shows what happens.

## Numbers

A number may have a fraction, an exponent, and a letter that scales it:

| Letter | Factor | | Letter | Factor |
| --- | --- | --- | --- | --- |
| `t` | 10¹² | | `u` | 10⁻⁶ |
| `g` | 10⁹ | | `n` | 10⁻⁹ |
| `meg` | 10⁶ | | `p` | 10⁻¹² |
| `k` | 10³ | | `f` | 10⁻¹⁵ |
| `m` | 10⁻³ | | `a` | 10⁻¹⁸ |
| `mil` | 25.4 · 10⁻⁶ | | | |

`mil` is a thousandth of an inch, in metres. What stands behind the letter is a unit for the reader and is ignored:
`10uF` is `10u`. This makes four traps:

| You write | SPICE reads | Write |
| --- | --- | --- |
| `1M` | 1 milli | `1meg` |
| `1F` | 1 femto | `1` |
| `5A` | 5 atto | `5` |
| `2 k` | 2, and then a `k` that belongs nowhere | `2k` |

```spice deck
The traps with units
V1 a 0 1
R1 a 0 1M
R2 a 0 1meg
R3 a 0 1e3k
R4 a 0 5V
R5 a 0 100mil
.op
.print op @r1[r] @r2[r] @r3[r] @r4[r] @r5[r]
.end
```

`@r1[r]` is the resistance of `R1` as the simulator understood it. `1M` became 1.0 mΩ<!-- = op @r1[r] -->, `1meg` and
`1e3k` are both 1.0 MΩ<!-- = op @r3[r] -->, and the V of `5V` does nothing: 5.0 Ω<!-- = op @r4[r] -->. When in doubt
about a value, print it like this.

Only the last trap in the table gives a message. The others are valid numbers.

## Try it

- Write `R2 mid 0 2 k` in a divider, and read the message.
  <!-- try to fail: circuit 2: with R2 mid 0 2 k -->
- Put `.end` before `R2`. The warning tells you that something is left out.
- Write the traps with units as you mean them, until all five resistances are right.

## Question

A netlist has these lines. Which value do the two capacitors have?

```spice
C1 a 0 100
C2 b 0 0.1MF
+  ic=2
```

<!-- ask C2 in F within 1 %: 100e-6 -->

<details>
<summary>Answer</summary>

`C1` has 100 F, as much as a large supercapacitor. The author meant 100 pF or 100 uF, and SPICE cannot know which.
`C2` has 0.1 mF, or 100 uF: `M` is milli, and `F` behind it is a unit. Then `ic=2` belongs to `C2`, because the `+`
continues its line.

</details>

A shorter form of this lesson, with a larger circuit, is lesson 2 of Learn SPICE, [Writing a netlist](../netlists.md).
