//! PDF functions (docs/adr/0065).

use super::*;
use crate::pdf::tests::build_pdf_bytes;

fn n(s: &str) -> Fixed {
    Fixed::parse(s.as_bytes()).unwrap()
}

/// A document whose objects from 2 are the given bodies.
fn document(bodies: &[Vec<u8>]) -> Document {
    let mut objects = vec![b"<< /Type /Catalog >>".to_vec()];
    objects.extend(bodies.iter().cloned());
    Document::parse(&build_pdf_bytes(&objects, "")).unwrap()
}

pub(super) fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    body.extend(data);
    body.extend(b"\nendstream");
    body
}

/// The function of object 2.
pub(super) fn load(bodies: &[Vec<u8>]) -> Result<Arc<Function>> {
    let doc = document(bodies);
    Function::load(
        &doc,
        &Object::Ref(Ref {
            num: 2,
            generation: 0,
        }),
    )
}

/// A type 4 function of `inputs` inputs in [-1000 1000] and `outputs`
/// outputs in [-1000 1000].
pub(super) fn calculator(inputs: usize, outputs: usize, program: &str) -> Result<Arc<Function>> {
    let domain = "-1000 1000 ".repeat(inputs);
    let range = "-1000 1000 ".repeat(outputs);
    load(&[stream(
        &format!("/FunctionType 4 /Domain [{domain}] /Range [{range}]"),
        program.as_bytes(),
    )])
}

/// Runs a program; a program without inputs gets one, which it pops
/// first, as a function has one input at least.
fn run(program: &str, inputs: &[&str], outputs: usize) -> Result<Vec<Fixed>> {
    let (program, inputs) = if inputs.is_empty() {
        (program.replacen('{', "{ pop", 1), &["0"][..])
    } else {
        (program.to_string(), inputs)
    };
    let f = calculator(inputs.len(), outputs, &program)?;
    f.eval(&inputs.iter().map(|v| n(v)).collect::<Vec<_>>())
}

fn one(program: &str) -> Fixed {
    run(program, &[], 1).unwrap()[0]
}

// --- A2: each operator of type 4 against a value computed by hand

#[test]
fn adr0065_a2_arithmetic_operators() {
    assert_eq!(one("{ 2 3 add }"), n("5"));
    assert_eq!(one("{ 2 3 sub }"), n("-1"));
    assert_eq!(one("{ 2.5 4 mul }"), n("10"));
    assert_eq!(one("{ 1 4 div }"), n("0.25"));
    assert_eq!(one("{ 7 2 idiv }"), n("3"));
    assert_eq!(one("{ -7 2 idiv }"), n("-3"));
    assert_eq!(one("{ 7.9 2.9 idiv }"), n("3"));
    assert_eq!(one("{ 7 3 mod }"), n("1"));
    assert_eq!(one("{ -7 3 mod }"), n("-1"));
    assert_eq!(one("{ 7.5 3 mod }"), n("1"));
    assert_eq!(one("{ 3 neg }"), n("-3"));
    assert_eq!(one("{ -3.5 abs }"), n("3.5"));
    assert_eq!(one("{ 2.5 ceiling }"), n("3"));
    assert_eq!(one("{ -2.5 ceiling }"), n("-2"));
    assert_eq!(one("{ 2.5 floor }"), n("2"));
    assert_eq!(one("{ -2.5 floor }"), n("-3"));
    assert_eq!(one("{ 2.5 round }"), n("3"));
    assert_eq!(one("{ -2.5 round }"), n("-2"));
    assert_eq!(one("{ 2.4 round }"), n("2"));
    assert_eq!(one("{ 2.7 truncate }"), n("2"));
    assert_eq!(one("{ -2.7 truncate }"), n("-2"));
    assert_eq!(one("{ -2.7 cvi }"), n("-2"));
    assert_eq!(one("{ 2.7 cvi }"), n("2"));
    assert_eq!(one("{ 2.5 cvr }"), n("2.5"));
}

#[test]
fn adr0065_a2_mathematical_operators() {
    assert_eq!(one("{ 16 sqrt }"), n("4"));
    assert_eq!(one("{ 30 sin }"), n("0.5"));
    assert_eq!(one("{ 60 cos }"), n("0.5"));
    assert_eq!(one("{ 1 1 atan }"), n("45"));
    assert_eq!(one("{ -1 0 atan }"), n("270"));
    assert_eq!(one("{ 2 9 exp }"), n("512"));
    assert_eq!(one("{ -2 3 exp }"), n("-8"));
    assert_eq!(one("{ 4 0.5 exp }"), n("2"));
    assert_eq!(one("{ 1 ln }"), n("0"));
    assert_eq!(one("{ 100 log }"), n("2"));
    // ln 2 = 0.693147180559945…, 2976821787.1… units of 2^-32.
    assert_eq!(one("{ 2 ln }"), Fixed::from_raw(2_977_044_472));
}

#[test]
fn adr0065_a2_relational_and_boolean_operators() {
    let truth = |program: &str| one(&format!("{{ {program} {{ 1 }} {{ 0 }} ifelse }}"));
    assert_eq!(truth("1 1 eq"), n("1"));
    assert_eq!(truth("1 2 eq"), n("0"));
    assert_eq!(truth("true true eq"), n("1"));
    assert_eq!(truth("1 true eq"), n("0"));
    assert_eq!(truth("1 2 ne"), n("1"));
    assert_eq!(truth("2 1 gt"), n("1"));
    assert_eq!(truth("1 1 gt"), n("0"));
    assert_eq!(truth("1 1 ge"), n("1"));
    assert_eq!(truth("1 2 lt"), n("1"));
    assert_eq!(truth("2 2 le"), n("1"));
    assert_eq!(truth("true false and"), n("0"));
    assert_eq!(truth("true false or"), n("1"));
    assert_eq!(truth("true true xor"), n("0"));
    assert_eq!(truth("false not"), n("1"));
    assert_eq!(truth("true"), n("1"));
    assert_eq!(truth("false"), n("0"));
    assert_eq!(one("{ 12 10 and }"), n("8"));
    assert_eq!(one("{ 12 10 or }"), n("14"));
    assert_eq!(one("{ 12 10 xor }"), n("6"));
    assert_eq!(one("{ 5 not }"), n("-6"));
    assert_eq!(one("{ 1 4 bitshift }"), n("16"));
    assert_eq!(one("{ 16 -2 bitshift }"), n("4"));
}

#[test]
fn adr0065_a2_conditional_and_stack_operators() {
    assert_eq!(one("{ 1 true { 1 add } if }"), n("2"));
    assert_eq!(one("{ 1 false { 1 add } if }"), n("1"));
    assert_eq!(one("{ 1 2 pop }"), n("1"));
    assert_eq!(one("{ 3 dup mul }"), n("9"));
    assert_eq!(one("{ 1 2 exch sub }"), n("1"));
    assert_eq!(
        run("{ 1 2 2 copy }", &[], 4).unwrap(),
        [1, 2, 1, 2].map(|v| n(&v.to_string()))
    );
    assert_eq!(one("{ 5 6 7 2 index }"), n("5"));
    assert_eq!(
        run("{ 1 2 3 3 1 roll }", &[], 3).unwrap(),
        [3, 1, 2].map(|v| n(&v.to_string()))
    );
    assert_eq!(
        run("{ 1 2 3 3 -1 roll }", &[], 3).unwrap(),
        [2, 3, 1].map(|v| n(&v.to_string()))
    );
    // The inputs are on the stack, and the outputs are the top values.
    assert_eq!(run("{ add }", &["2", "3"], 1).unwrap(), [n("5")]);
    assert_eq!(run("{ exch }", &["2", "3"], 2).unwrap(), [n("3"), n("2")]);
    // A comment and a nested ifelse.
    assert_eq!(
        one(
            "{ % a comment\n 2 dup 1 gt { dup 2 gt { 10 } { 20 } ifelse } { 30 } ifelse exch pop }"
        ),
        n("20")
    );
}

#[test]
fn adr0065_a2_inputs_and_outputs_are_clipped() {
    let f = load(&[stream(
        "/FunctionType 4 /Domain [0 1] /Range [0 2]",
        b"{ 10 mul }",
    )])
    .unwrap();
    assert_eq!(f.eval(&[n("0.125")]).unwrap(), [n("1.25")]);
    assert_eq!(f.eval(&[n("5")]).unwrap(), [n("2")]);
    assert_eq!(f.eval(&[n("-5")]).unwrap(), [n("0")]);
}

#[test]
fn adr0065_a2_malformed_programs_are_errors() {
    for program in [
        "1 2 add",
        "{ 1 2 add",
        "{ add }",
        "{ 1 { 2 } }",
        "{ 1 foo }",
        "{ true }",
    ] {
        let e = run(program, &[], 1);
        assert!(
            e.as_ref()
                .is_err_and(|e| e.message() == "malformed PostScript function"),
            "{program}: {e:?}"
        );
    }
}

// --- I7: the errors of a division by zero and of the limits

#[test]
fn adr0065_i7_a_division_by_zero_is_an_undefined_result() {
    for program in [
        "{ 1 0 div }",
        "{ 1 0 idiv }",
        "{ 1 0 mod }",
        "{ 0 ln }",
        "{ -1 log }",
        "{ -1 sqrt }",
        "{ 0 0 atan }",
        "{ 0 -1 exp }",
        "{ -2 0.5 exp }",
    ] {
        assert_eq!(
            run(program, &[], 1).unwrap_err().message(),
            "undefined result in a PostScript function",
            "{program}"
        );
    }
}

/// `levels` nested type 3 functions around a type 2, as objects from 2.
fn nested(levels: usize) -> Vec<Vec<u8>> {
    let mut bodies: Vec<Vec<u8>> = (0..levels)
        .map(|i| {
            format!(
                "<< /FunctionType 3 /Domain [0 1] /Functions [{} 0 R] /Bounds [] /Encode [0 1] >>",
                i + 3
            )
            .into_bytes()
        })
        .collect();
    bodies.push(b"<< /FunctionType 2 /Domain [0 1] /N 1 >>".to_vec());
    bodies
}

#[test]
fn adr0065_i7_nine_nested_functions_are_too_complex() {
    // Eight levels, the type 2 included, are read.
    assert_eq!(
        load(&nested(7)).unwrap().eval(&[n("0.5")]).unwrap(),
        [n("0.5")]
    );
    for levels in [8, 9, 20] {
        assert_eq!(
            load(&nested(levels)).unwrap_err().message(),
            "function too complex"
        );
    }
    // A function that calls itself is too complex too.
    let cycle = load(&[
        b"<< /FunctionType 3 /Domain [0 1] /Functions [2 0 R] /Bounds [] /Encode [0 1] >>".to_vec(),
    ]);
    assert_eq!(cycle.unwrap_err().message(), "function too complex");
}

#[test]
fn adr0065_i7_too_many_operations_or_samples_are_too_complex() {
    // 2^16 operations are run, the pop of the input included; two more
    // are too many.
    let program = |pairs: usize| format!("{{ pop {} 1 }}", "1 pop ".repeat(pairs));
    assert!(run(&program((1 << 15) - 1), &["0"], 1).is_ok());
    assert_eq!(
        run(&program(1 << 15), &["0"], 1).unwrap_err().message(),
        "function too complex"
    );
    // The operations of a procedure count.
    let looped = format!("{{ true {{ {} }} if }}", "1 pop ".repeat(1 << 15));
    assert_eq!(
        run(&looped, &[], 0).unwrap_err().message(),
        "function too complex"
    );
    // 2^24 samples and one more.
    let sampled = |size: &str| {
        load(&[stream(
            &format!(
                "/FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [{size}] /BitsPerSample 1"
            ),
            &[0; 4],
        )])
    };
    assert_eq!(
        sampled("4097 4096").unwrap_err().message(),
        "function too complex"
    );
    assert!(
        sampled("4096 4096")
            .unwrap_err()
            .message()
            .contains("enough samples")
    );
}

// --- Type 0

#[test]
fn adr0065_i6_a_sampled_function_interpolates_its_samples() {
    // Two inputs of 2 × 3 samples of 8 bits, two outputs.
    let samples: Vec<u8> = vec![0, 255, 100, 155, 200, 55, 50, 205, 150, 105, 250, 5];
    let f = load(&[stream(
        "/FunctionType 0 /Domain [0 1 0 2] /Range [0 1 0 1] /Size [2 3] /BitsPerSample 8",
        &samples,
    )])
    .unwrap();
    // At the sample points.
    assert_eq!(f.eval(&[n("0"), n("0")]).unwrap(), [n("0"), n("1")]);
    assert_eq!(
        f.eval(&[n("1"), n("0")]).unwrap()[0],
        Fixed::from_raw(1_684_300_900)
    );
    // Between: (0 + 100) / 2 = 50 of 255.
    let half = f.eval(&[n("0.5"), n("0")]).unwrap();
    assert_eq!(half[0], Fixed::from_raw(842_150_450));
    // Bilinear: the mean of 200, 50, 150 and 250 is 162.5 of 255.
    let middle = f.eval(&[n("0.5"), n("1.5")]).unwrap();
    assert_eq!(middle[0], Fixed::from_raw(2_736_988_963));
    // Clipped to the domain.
    assert_eq!(
        f.eval(&[n("9"), n("9")]).unwrap()[0],
        f.eval(&[n("1"), n("2")]).unwrap()[0]
    );
}

#[test]
fn adr0065_i6_a_sampled_function_reads_every_width_of_samples() {
    for (bits, data, last) in [
        (1, vec![0b0100_0000], 1u64),
        (2, vec![0b0011_0000], 3),
        (4, vec![0x0f], 15),
        (8, vec![0, 255], 255),
        (12, vec![0x00, 0x0f, 0xff], 4095),
        (16, vec![0, 0, 0xff, 0xff], 65535),
        (24, vec![0, 0, 0, 0xff, 0xff, 0xff], (1 << 24) - 1),
        (32, vec![0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff], (1 << 32) - 1),
    ] {
        let f = load(&[stream(
            &format!("/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [2] /BitsPerSample {bits}"),
            &data,
        )])
        .unwrap();
        assert_eq!(f.eval(&[n("0")]).unwrap(), [n("0")], "{bits}");
        assert_eq!(f.eval(&[n("1")]).unwrap(), [n("1")], "{bits} {last}");
    }
}

#[test]
fn adr0065_i6_encode_decode_and_order_3() {
    // Encode reverses the table; Decode maps the samples to [10 20].
    let f = load(&[stream(
        "/FunctionType 0 /Domain [0 1] /Range [0 100] /Size [2] /BitsPerSample 8 /Encode [1 0] /Decode [10 20] /Order 3",
        &[0, 255],
    )])
    .unwrap();
    assert_eq!(f.eval(&[n("0")]).unwrap(), [n("20")]);
    assert_eq!(f.eval(&[n("1")]).unwrap(), [n("10")]);
    assert_eq!(f.eval(&[n("0.25")]).unwrap(), [n("17.5")]);
}

// --- Types 2 and 3

#[test]
fn adr0065_i2_an_exponential_function_of_any_exponent() {
    let f = |exponent: &str| {
        load(&[
            format!("<< /FunctionType 2 /Domain [0 1] /C0 [0 1] /C1 [1 0] /N {exponent} >>")
                .into_bytes(),
        ])
        .unwrap()
    };
    assert_eq!(f("1").eval(&[n("0.25")]).unwrap(), [n("0.25"), n("0.75")]);
    assert_eq!(f("2").eval(&[n("0.5")]).unwrap(), [n("0.25"), n("0.75")]);
    assert_eq!(f("0.5").eval(&[n("0.25")]).unwrap(), [n("0.5"), n("0.5")]);
    assert_eq!(f("3").outputs(), 2);
}

#[test]
fn adr0065_i6_a_stitching_function_picks_its_piece() {
    let f = load(&[
        b"<< /FunctionType 3 /Domain [0 1] /Functions [3 0 R 4 0 R] /Bounds [0.5] /Encode [0 1 1 0] >>"
            .to_vec(),
        b"<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>".to_vec(),
        b"<< /FunctionType 2 /Domain [0 1] /C0 [2] /C1 [3] /N 1 >>".to_vec(),
    ])
    .unwrap();
    assert_eq!(f.eval(&[n("0.25")]).unwrap(), [n("0.5")]);
    // The bound belongs to the piece above it, whose Encode is reversed.
    assert_eq!(f.eval(&[n("0.5")]).unwrap(), [n("3")]);
    assert_eq!(f.eval(&[n("0.75")]).unwrap(), [n("2.5")]);
    assert_eq!(f.eval(&[n("1")]).unwrap(), [n("2")]);
}

// --- I4: a type 4 function and the type 0 function of its samples agree

/// A random expression of the input `x` on the stack: arithmetic,
/// comparisons and branches.
enum Expr {
    X,
    Constant(i64),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, i64),
    Branch(Box<Expr>, Box<Expr>, Box<Expr>, Box<Expr>),
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn expr(&mut self, depth: usize) -> Expr {
        let leaf = depth == 0 || self.below(3) == 0;
        if leaf {
            return if self.below(2) == 0 {
                Expr::X
            } else {
                Expr::Constant(self.below(9) as i64 - 4)
            };
        }
        let kind = self.below(5);
        let divisor = [1, 2, 3, 4, -2, 5][self.below(6) as usize];
        let mut sub = || Box::new(self.expr(depth - 1));
        match kind {
            0 => Expr::Add(sub(), sub()),
            1 => Expr::Sub(sub(), sub()),
            2 => Expr::Mul(sub(), sub()),
            3 => Expr::Div(sub(), divisor),
            _ => Expr::Branch(sub(), sub(), sub(), sub()),
        }
    }
}

impl Expr {
    /// The program that pushes the value, with `above` values over the
    /// input `x` on the stack.
    fn program(&self, above: usize) -> String {
        let pair = |a: &Expr, b: &Expr| format!("{} {}", a.program(above), b.program(above + 1));
        match self {
            Expr::X => format!("{above} index"),
            Expr::Constant(c) => c.to_string(),
            Expr::Add(a, b) => format!("{} add", pair(a, b)),
            Expr::Sub(a, b) => format!("{} sub", pair(a, b)),
            Expr::Mul(a, b) => format!("{} mul", pair(a, b)),
            Expr::Div(a, d) => format!("{} {d} div", a.program(above)),
            Expr::Branch(a, b, c, d) => format!(
                "{} lt {{ {} }} {{ {} }} ifelse",
                pair(a, b),
                c.program(above),
                d.program(above)
            ),
        }
    }

    /// The value in the semantics of the calculator: rounded products and
    /// quotients of fixed-point numbers.
    fn value(&self, x: Fixed) -> Fixed {
        match self {
            Expr::X => x,
            Expr::Constant(c) => Fixed::from_int(*c).unwrap(),
            Expr::Add(a, b) => a.value(x).checked_add(b.value(x)).unwrap(),
            Expr::Sub(a, b) => a.value(x).checked_sub(b.value(x)).unwrap(),
            Expr::Mul(a, b) => a.value(x).checked_mul(b.value(x)).unwrap(),
            Expr::Div(a, d) => a
                .value(x)
                .checked_div(Fixed::from_int(*d).unwrap())
                .unwrap(),
            Expr::Branch(a, b, c, d) => {
                if a.value(x) < b.value(x) {
                    c.value(x)
                } else {
                    d.value(x)
                }
            }
        }
    }
}

#[test]
fn adr0065_i4_a_calculator_function_agrees_with_its_samples() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let points = 17;
    for _ in 0..200 {
        let expr = random.expr(3);
        // The program leaves x below the value; exch pop keeps the value.
        let program = format!("{{ {} exch pop }}", expr.program(0));
        let calculator = load(&[stream(
            "/FunctionType 4 /Domain [0 16] /Range [-1000 1000]",
            program.as_bytes(),
        )])
        .unwrap();
        // The samples at x = 0, 1, …, 16, as 32-bit integers of the
        // value in units of 2^-16 offset by 2^31, decoded by Decode.
        let values: Vec<Fixed> = (0..points)
            .map(|i| {
                expr.value(Fixed::from_int(i).unwrap())
                    .clamp(n("-1000"), n("1000"))
            })
            .collect();
        let samples: Vec<u8> = values
            .iter()
            .flat_map(|v| ((v.to_units(16) + (1 << 31)) as u32).to_be_bytes())
            .collect();
        let sampled = load(&[stream(
            &format!(
                "/FunctionType 0 /Domain [0 16] /Range [-1000 1000] /Size [{points}] /BitsPerSample 32 /Decode [-32768 32767.9999847412109375]"
            ),
            &samples,
        )])
        .unwrap();
        for i in 0..points {
            let x = Fixed::from_int(i).unwrap();
            let a = calculator.eval(&[x]).unwrap()[0];
            let b = sampled.eval(&[x]).unwrap()[0];
            assert_eq!(a, values[i as usize], "{program} at {i}");
            // The samples hold 16 fraction bits.
            assert!(
                (a.raw() - b.raw()).abs() <= (1 << 15) + 1,
                "{program} at {i}: {a} {b}"
            );
        }
    }
}
