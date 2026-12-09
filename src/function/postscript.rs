//! Type 4 functions: programs of the PostScript calculator (ISO 32000-2
//! 7.10.5, docs/adr/0065).
//!
//! The stack holds fixed-point numbers and booleans; integers and reals
//! are not told apart. `cvi` truncates toward zero, and `idiv` and `mod`
//! truncate their operands to integers first.

use super::{MAX_OPERATIONS, too_complex};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, math};

/// The most values on the stack (ISO 32000-2 7.10.5.1).
const MAX_STACK: usize = 100;
/// The most nested procedures.
const MAX_NESTING: usize = 64;

fn malformed() -> Error {
    Error::new("malformed PostScript function")
}

fn undefined() -> Error {
    Error::new("undefined result in a PostScript function")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Number(Fixed),
    Bool(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    Abs,
    Add,
    Atan,
    Ceiling,
    Cos,
    Cvi,
    Cvr,
    Div,
    Exp,
    Floor,
    Idiv,
    Ln,
    Log,
    Mod,
    Mul,
    Neg,
    Round,
    Sin,
    Sqrt,
    Sub,
    Truncate,
    And,
    Bitshift,
    Eq,
    Ge,
    Gt,
    Le,
    Lt,
    Ne,
    Not,
    Or,
    Xor,
    Copy,
    Dup,
    Exch,
    Index,
    Pop,
    Roll,
}

impl Operator {
    fn from_name(name: &[u8]) -> Option<Operator> {
        use Operator::*;
        Some(match name {
            b"abs" => Abs,
            b"add" => Add,
            b"atan" => Atan,
            b"ceiling" => Ceiling,
            b"cos" => Cos,
            b"cvi" => Cvi,
            b"cvr" => Cvr,
            b"div" => Div,
            b"exp" => Exp,
            b"floor" => Floor,
            b"idiv" => Idiv,
            b"ln" => Ln,
            b"log" => Log,
            b"mod" => Mod,
            b"mul" => Mul,
            b"neg" => Neg,
            b"round" => Round,
            b"sin" => Sin,
            b"sqrt" => Sqrt,
            b"sub" => Sub,
            b"truncate" => Truncate,
            b"and" => And,
            b"bitshift" => Bitshift,
            b"eq" => Eq,
            b"ge" => Ge,
            b"gt" => Gt,
            b"le" => Le,
            b"lt" => Lt,
            b"ne" => Ne,
            b"not" => Not,
            b"or" => Or,
            b"xor" => Xor,
            b"copy" => Copy,
            b"dup" => Dup,
            b"exch" => Exch,
            b"index" => Index,
            b"pop" => Pop,
            b"roll" => Roll,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Push(Value),
    Operator(Operator),
    If(Vec<Item>),
    IfElse(Vec<Item>, Vec<Item>),
}

/// A parsed program.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Program(Vec<Item>);

/// A token of the program.
enum Token<'a> {
    Open,
    Close,
    Word(&'a [u8]),
}

fn tokens(source: &[u8]) -> impl Iterator<Item = Token<'_>> {
    let mut rest = source;
    std::iter::from_fn(move || {
        loop {
            match rest.first()? {
                c if c.is_ascii_whitespace() || *c == 0 => rest = &rest[1..],
                b'%' => {
                    let end = rest
                        .iter()
                        .position(|&c| c == b'\n' || c == b'\r')
                        .unwrap_or(rest.len());
                    rest = &rest[end..];
                }
                b'{' => {
                    rest = &rest[1..];
                    return Some(Token::Open);
                }
                b'}' => {
                    rest = &rest[1..];
                    return Some(Token::Close);
                }
                _ => {
                    let end = rest
                        .iter()
                        .position(|&c| {
                            c.is_ascii_whitespace() || matches!(c, 0 | b'{' | b'}' | b'%')
                        })
                        .unwrap_or(rest.len());
                    let (word, tail) = rest.split_at(end);
                    rest = tail;
                    return Some(Token::Word(word));
                }
            }
        }
    })
}

/// An item while a procedure is read: a procedure waits for its `if` or
/// `ifelse`.
enum Pending {
    Item(Item),
    Procedure(Vec<Item>),
}

fn procedure<'a>(
    tokens: &mut impl Iterator<Item = Token<'a>>,
    nesting: usize,
) -> Result<Vec<Item>> {
    if nesting > MAX_NESTING {
        return Err(too_complex());
    }
    let mut items: Vec<Pending> = Vec::new();
    loop {
        let item = match tokens.next().ok_or_else(malformed)? {
            Token::Close => break,
            Token::Open => Pending::Procedure(procedure(tokens, nesting + 1)?),
            Token::Word(b"true") => Pending::Item(Item::Push(Value::Bool(true))),
            Token::Word(b"false") => Pending::Item(Item::Push(Value::Bool(false))),
            Token::Word(b"if") => match items.pop() {
                Some(Pending::Procedure(p)) => Pending::Item(Item::If(p)),
                _ => return Err(malformed()),
            },
            Token::Word(b"ifelse") => match (items.pop(), items.pop()) {
                (Some(Pending::Procedure(b)), Some(Pending::Procedure(a))) => {
                    Pending::Item(Item::IfElse(a, b))
                }
                _ => return Err(malformed()),
            },
            Token::Word(word) => match Operator::from_name(word) {
                Some(op) => Pending::Item(Item::Operator(op)),
                None => Pending::Item(Item::Push(Value::Number(
                    Fixed::parse(word).map_err(|_| malformed())?,
                ))),
            },
        };
        items.push(item);
    }
    items
        .into_iter()
        .map(|item| match item {
            Pending::Item(item) => Ok(item),
            Pending::Procedure(_) => Err(malformed()),
        })
        .collect()
}

impl Program {
    /// Parses `{ … }`.
    pub(super) fn parse(source: &[u8]) -> Result<Program> {
        let mut tokens = tokens(source);
        match tokens.next() {
            Some(Token::Open) => {}
            _ => return Err(malformed()),
        }
        let items = procedure(&mut tokens, 0)?;
        if tokens.next().is_some() {
            return Err(malformed());
        }
        Ok(Program(items))
    }

    /// Runs the program on the inputs and returns the top `outputs`
    /// numbers of the stack.
    pub(super) fn run(&self, inputs: &[Fixed], outputs: usize) -> Result<Vec<Fixed>> {
        let mut machine = Machine {
            stack: inputs.iter().map(|&v| Value::Number(v)).collect(),
            operations: 0,
        };
        if machine.stack.len() > MAX_STACK {
            return Err(too_complex());
        }
        machine.run(&self.0)?;
        let start = machine
            .stack
            .len()
            .checked_sub(outputs)
            .ok_or_else(malformed)?;
        machine.stack[start..]
            .iter()
            .map(|v| match v {
                Value::Number(n) => Ok(*n),
                Value::Bool(_) => Err(malformed()),
            })
            .collect()
    }
}

struct Machine {
    stack: Vec<Value>,
    operations: usize,
}

/// The integer of a value truncated toward zero.
fn truncated(v: Fixed) -> i64 {
    let r = v.raw();
    if r < 0 { -((-r) >> 32) } else { r >> 32 }
}

fn integer(v: i64) -> Result<Value> {
    Fixed::from_int(v).map(Value::Number)
}

impl Machine {
    fn pop(&mut self) -> Result<Value> {
        self.stack.pop().ok_or_else(malformed)
    }

    fn number(&mut self) -> Result<Fixed> {
        match self.pop()? {
            Value::Number(n) => Ok(n),
            Value::Bool(_) => Err(malformed()),
        }
    }

    fn boolean(&mut self) -> Result<bool> {
        match self.pop()? {
            Value::Bool(b) => Ok(b),
            Value::Number(_) => Err(malformed()),
        }
    }

    /// A count operand: a non-negative integer.
    fn count(&mut self) -> Result<usize> {
        let n = self.number()?;
        if n.raw() & 0xffff_ffff != 0 || n < Fixed::ZERO {
            return Err(malformed());
        }
        Ok(n.floor() as usize)
    }

    fn push(&mut self, v: Value) -> Result<()> {
        if self.stack.len() >= MAX_STACK {
            return Err(too_complex());
        }
        self.stack.push(v);
        Ok(())
    }

    fn run(&mut self, items: &[Item]) -> Result<()> {
        items.iter().try_for_each(|item| {
            self.operations += 1;
            if self.operations > MAX_OPERATIONS {
                return Err(too_complex());
            }
            match item {
                Item::Push(v) => self.push(*v),
                Item::Operator(op) => self.operate(*op),
                Item::If(p) => {
                    if self.boolean()? {
                        self.run(p)
                    } else {
                        Ok(())
                    }
                }
                Item::IfElse(a, b) => {
                    if self.boolean()? {
                        self.run(a)
                    } else {
                        self.run(b)
                    }
                }
            }
        })
    }

    fn unary(&mut self, f: impl FnOnce(Fixed) -> Result<Fixed>) -> Result<()> {
        let a = self.number()?;
        self.push(Value::Number(f(a)?))
    }

    fn binary(&mut self, f: impl FnOnce(Fixed, Fixed) -> Result<Value>) -> Result<()> {
        let b = self.number()?;
        let a = self.number()?;
        self.push(f(a, b)?)
    }

    fn integers(&mut self, f: impl FnOnce(i64, i64) -> Result<i64>) -> Result<()> {
        self.binary(|a, b| integer(f(truncated(a), truncated(b))?))
    }

    /// `and`, `or` and `xor`: logical of booleans, bitwise of integers.
    fn logical(&mut self, f: impl Fn(i64, i64) -> i64) -> Result<()> {
        let b = self.pop()?;
        let a = self.pop()?;
        let v = match (a, b) {
            (Value::Bool(a), Value::Bool(b)) => Value::Bool(f(i64::from(a), i64::from(b)) != 0),
            (Value::Number(a), Value::Number(b)) => integer(f(truncated(a), truncated(b)))?,
            _ => return Err(malformed()),
        };
        self.push(v)
    }

    fn compare(&mut self, f: impl FnOnce(Fixed, Fixed) -> bool) -> Result<()> {
        self.binary(|a, b| Ok(Value::Bool(f(a, b))))
    }

    fn operate(&mut self, op: Operator) -> Result<()> {
        use Operator::*;
        let number = |v: Fixed| Ok(Value::Number(v));
        let whole = |v: i64| Fixed::from_int(v);
        match op {
            Abs => self.unary(Fixed::abs),
            Add => self.binary(|a, b| number(a.checked_add(b)?)),
            Sub => self.binary(|a, b| number(a.checked_sub(b)?)),
            Mul => self.binary(|a, b| number(a.checked_mul(b)?)),
            Div => self.binary(|a, b| {
                if b == Fixed::ZERO {
                    return Err(undefined());
                }
                number(a.checked_div(b)?)
            }),
            Idiv => self.integers(|a, b| a.checked_div(b).ok_or_else(undefined)),
            Mod => self.integers(|a, b| a.checked_rem(b).ok_or_else(undefined)),
            Neg => self.unary(Fixed::checked_neg),
            Ceiling => self.unary(|a| whole(a.ceil())),
            Floor => self.unary(|a| whole(a.floor())),
            Round => self.unary(|a| whole(a.checked_add(Fixed::from_raw(1 << 31))?.floor())),
            Truncate | Cvi => self.unary(|a| whole(truncated(a))),
            Cvr => self.unary(Ok),
            Sqrt => self.unary(|a| {
                if a < Fixed::ZERO {
                    return Err(undefined());
                }
                math::sqrt(a)
            }),
            Sin => self.unary(math::sin_degrees),
            Cos => self.unary(math::cos_degrees),
            Atan => self.binary(|num, den| {
                if num == Fixed::ZERO && den == Fixed::ZERO {
                    return Err(undefined());
                }
                number(math::atan_degrees(num, den)?)
            }),
            Exp => self.binary(|base, exponent| {
                let integral = exponent.raw() & 0xffff_ffff == 0;
                if (base == Fixed::ZERO && exponent < Fixed::ZERO)
                    || (base < Fixed::ZERO && !integral)
                {
                    return Err(undefined());
                }
                number(math::pow(base, exponent)?)
            }),
            Ln | Log => self.unary(|a| {
                if a <= Fixed::ZERO {
                    return Err(undefined());
                }
                if op == Ln {
                    math::ln(a)
                } else {
                    math::log10(a)
                }
            }),
            And => self.logical(|a, b| a & b),
            Or => self.logical(|a, b| a | b),
            Xor => self.logical(|a, b| a ^ b),
            Not => match self.pop()? {
                Value::Bool(b) => self.push(Value::Bool(!b)),
                Value::Number(n) => self.push(integer(!truncated(n))?),
            },
            Bitshift => self.integers(|a, shift| {
                // On 32-bit integers, as PostScript has them.
                let a = i32::try_from(a).map_err(|_| Error::overflow())?;
                Ok(i64::from(match shift {
                    s if s >= 32 || s <= -32 => 0,
                    s if s >= 0 => a.wrapping_shl(s as u32),
                    s => ((a as u32) >> (-s) as u32) as i32,
                }))
            }),
            Eq | Ne => {
                let b = self.pop()?;
                let a = self.pop()?;
                self.push(Value::Bool((a == b) == (op == Eq)))
            }
            Ge => self.compare(|a, b| a >= b),
            Gt => self.compare(|a, b| a > b),
            Le => self.compare(|a, b| a <= b),
            Lt => self.compare(|a, b| a < b),
            Pop => self.pop().map(drop),
            Dup => {
                let a = *self.stack.last().ok_or_else(malformed)?;
                self.push(a)
            }
            Exch => {
                let b = self.pop()?;
                let a = self.pop()?;
                self.push(b)?;
                self.push(a)
            }
            Copy => {
                let n = self.count()?;
                let start = self.stack.len().checked_sub(n).ok_or_else(malformed)?;
                if self.stack.len() + n > MAX_STACK {
                    return Err(too_complex());
                }
                self.stack.extend_from_within(start..);
                Ok(())
            }
            Index => {
                let n = self.count()?;
                let i = self
                    .stack
                    .len()
                    .checked_sub(n + 1)
                    .ok_or_else(malformed)?;
                self.push(self.stack[i])
            }
            Roll => {
                let j = truncated(self.number()?);
                let n = self.count()?;
                let start = self.stack.len().checked_sub(n).ok_or_else(malformed)?;
                if n > 0 {
                    let shift = j.rem_euclid(n as i64) as usize;
                    self.stack[start..].rotate_right(shift);
                }
                Ok(())
            }
        }
    }
}
