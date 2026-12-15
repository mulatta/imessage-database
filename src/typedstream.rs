use std::collections::{HashMap, hash_map};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct AttributedString {
    pub text: String,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub utf16_len: usize,
    pub attributes: Vec<(String, Value)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    String(String),
    Integer(i64),
    Float(f64),
    Data(Vec<u8>),
    Array(Vec<Value>),
    Dictionary(Vec<(String, Value)>),
    Object { class: String, fields: Vec<Value> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DecodeError {
    NotTypedstream,
    Truncated,
    Malformed,
    BadReference,
    InvalidUtf8,
    TooDeep,
    TooLarge,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DecodeError::NotTypedstream => "not a little-endian typedstream",
            DecodeError::Truncated => "typedstream ends early",
            DecodeError::Malformed => "typedstream is malformed",
            DecodeError::BadReference => "typedstream refers to an unknown entry",
            DecodeError::InvalidUtf8 => "typedstream string is not UTF-8",
            DecodeError::TooDeep => "typedstream nests too deeply",
            DecodeError::TooLarge => "typedstream expands too far",
        })
    }
}

impl std::error::Error for DecodeError {}

const SIGNATURE: &[u8] = b"\x04\x0bstreamtyped";
const INTEGER_2: u8 = 0x81;
const INTEGER_4: u8 = 0x82;
const FLOAT: u8 = 0x83;
const NEW: u8 = 0x84;
const NIL: u8 = 0x85;
const END: u8 = 0x86;
const LAST_TAG: u8 = 0x91;
const FIRST_REFERENCE: i64 = -110;
const MAX_DEPTH: usize = 64;
const BUDGET_PER_BYTE: usize = 64;
const BUDGET_BASE: usize = 1 << 16;

pub fn decode(blob: &[u8]) -> Result<AttributedString, DecodeError> {
    if !blob.starts_with(SIGNATURE) {
        return Err(DecodeError::NotTypedstream);
    }
    let mut reader = Reader {
        bytes: blob,
        position: SIGNATURE.len(),
        strings: Vec::new(),
        objects: Vec::new(),
        budget: blob
            .len()
            .saturating_mul(BUDGET_PER_BYTE)
            .saturating_add(BUDGET_BASE),
    };
    let head = reader.byte()?;
    reader.integer(head, false)?;
    let head = reader.byte()?;
    if reader.shared(head)? != Some(b"@") {
        return Err(DecodeError::Malformed);
    }
    let root = reader.object(0)?;
    if reader.position != blob.len() {
        return Err(DecodeError::Malformed);
    }
    match root {
        Value::Object { class, fields }
            if matches!(
                class.as_str(),
                "NSAttributedString" | "NSMutableAttributedString"
            ) =>
        {
            attributed_string(fields, &mut reader.budget)
        }
        _ => Err(DecodeError::Malformed),
    }
}

fn attributed_string(
    fields: Vec<Value>,
    budget: &mut usize,
) -> Result<AttributedString, DecodeError> {
    let mut fields = fields.into_iter();
    let Some(Value::String(text)) = fields.next() else {
        return Err(DecodeError::Malformed);
    };
    let mut seen: HashMap<i64, Vec<(String, Value)>> = HashMap::new();
    let mut runs = Vec::new();
    let mut covered = 0usize;
    while let Some(field) = fields.next() {
        let (Value::Integer(id), Some(Value::Integer(length))) = (field, fields.next()) else {
            return Err(DecodeError::Malformed);
        };
        let utf16_len = usize::try_from(length).map_err(|_| DecodeError::Malformed)?;
        covered = covered
            .checked_add(utf16_len)
            .ok_or(DecodeError::Malformed)?;
        let attributes = match seen.entry(id) {
            hash_map::Entry::Occupied(entry) => entry.into_mut(),
            hash_map::Entry::Vacant(entry) => {
                let Some(Value::Dictionary(attributes)) = fields.next() else {
                    return Err(DecodeError::Malformed);
                };
                entry.insert(attributes)
            }
        };
        spend(
            budget,
            attributes
                .iter()
                .map(|(key, value)| key.len() + weight(value))
                .sum(),
        )?;
        runs.push(Run {
            utf16_len,
            attributes: attributes.clone(),
        });
    }
    if covered != text.encode_utf16().count() {
        return Err(DecodeError::Malformed);
    }
    Ok(AttributedString { text, runs })
}

enum Slot {
    Pending,
    Class(String),
    Value(Value),
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    strings: Vec<&'a [u8]>,
    objects: Vec<Slot>,
    budget: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        let end = self
            .position
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(DecodeError::Truncated)?;
        let bytes = &self.bytes[self.position..end];
        self.position = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        self.take(N)?.try_into().map_err(|_| DecodeError::Truncated)
    }

    fn byte(&mut self) -> Result<u8, DecodeError> {
        Ok(self.array::<1>()?[0])
    }

    fn integer(&mut self, head: u8, signed: bool) -> Result<i64, DecodeError> {
        Ok(match head {
            INTEGER_2 if signed => i16::from_le_bytes(self.array()?).into(),
            INTEGER_2 => u16::from_le_bytes(self.array()?).into(),
            INTEGER_4 if signed => i32::from_le_bytes(self.array()?).into(),
            INTEGER_4 => u32::from_le_bytes(self.array()?).into(),
            0x80..=LAST_TAG => return Err(DecodeError::Malformed),
            _ if signed => (head as i8).into(),
            _ => head.into(),
        })
    }

    fn index(&mut self, head: u8) -> Result<usize, DecodeError> {
        let number = self.integer(head, true)?;
        usize::try_from(number - FIRST_REFERENCE).map_err(|_| DecodeError::BadReference)
    }

    fn unshared(&mut self, head: u8) -> Result<&'a [u8], DecodeError> {
        let len = self.integer(head, false)?;
        self.take(usize::try_from(len).map_err(|_| DecodeError::Malformed)?)
    }

    fn shared(&mut self, head: u8) -> Result<Option<&'a [u8]>, DecodeError> {
        match head {
            NIL => Ok(None),
            NEW => {
                let head = self.byte()?;
                let bytes = self.unshared(head)?;
                self.strings.push(bytes);
                Ok(Some(bytes))
            }
            _ => {
                let index = self.index(head)?;
                let bytes = self.strings.get(index).ok_or(DecodeError::BadReference)?;
                Ok(Some(bytes))
            }
        }
    }

    fn string(&mut self, bytes: &[u8]) -> Result<String, DecodeError> {
        spend(&mut self.budget, bytes.len())?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| DecodeError::InvalidUtf8)
    }

    fn class(&mut self, mut head: u8) -> Result<Option<String>, DecodeError> {
        let mut first = None;
        loop {
            match head {
                NIL => return Ok(first),
                NEW => {
                    let head_of_name = self.byte()?;
                    let name = self.shared(head_of_name)?.ok_or(DecodeError::Malformed)?;
                    let name = self.string(name)?;
                    let head_of_version = self.byte()?;
                    self.integer(head_of_version, true)?;
                    spend(&mut self.budget, name.len())?;
                    self.objects.push(Slot::Class(name.clone()));
                    first.get_or_insert(name);
                    head = self.byte()?;
                }
                _ => {
                    let index = self.index(head)?;
                    let Some(Slot::Class(name)) = self.objects.get(index) else {
                        return Err(DecodeError::BadReference);
                    };
                    if first.is_none() {
                        spend(&mut self.budget, name.len())?;
                        first = Some(name.clone());
                    }
                    return Ok(first);
                }
            }
        }
    }

    fn referenced(&mut self, head: u8) -> Result<Value, DecodeError> {
        let index = self.index(head)?;
        let Some(Slot::Value(value)) = self.objects.get(index) else {
            return Err(DecodeError::BadReference);
        };
        spend(&mut self.budget, weight(value))?;
        Ok(value.clone())
    }

    fn object(&mut self, depth: usize) -> Result<Value, DecodeError> {
        match self.byte()? {
            NIL => Ok(Value::Nil),
            NEW => {
                let slot = self.objects.len();
                self.objects.push(Slot::Pending);
                let head = self.byte()?;
                let class = self.class(head)?.ok_or(DecodeError::Malformed)?;
                let mut fields = Vec::new();
                loop {
                    let head = self.byte()?;
                    if head == END {
                        break;
                    }
                    let encoding = self.shared(head)?.ok_or(DecodeError::Malformed)?;
                    spend(&mut self.budget, encoding.len())?;
                    self.values(encoding, depth + 1, &mut fields)?;
                }
                let value = interpret(class, fields)?;
                spend(&mut self.budget, weight(&value))?;
                self.objects[slot] = Slot::Value(value.clone());
                Ok(value)
            }
            head => self.referenced(head),
        }
    }

    fn c_string(&mut self) -> Result<Value, DecodeError> {
        match self.byte()? {
            NIL => Ok(Value::Nil),
            NEW => {
                let head = self.byte()?;
                let bytes = self.shared(head)?.ok_or(DecodeError::Malformed)?;
                let text = self.string(bytes)?;
                spend(&mut self.budget, text.len())?;
                self.objects.push(Slot::Value(Value::String(text.clone())));
                Ok(Value::String(text))
            }
            head => self.referenced(head),
        }
    }

    fn values(
        &mut self,
        mut encoding: &'a [u8],
        depth: usize,
        values: &mut Vec<Value>,
    ) -> Result<(), DecodeError> {
        while !encoding.is_empty() {
            let (first, rest) = encoding.split_at(type_len(encoding)?);
            values.push(self.value(first, depth)?);
            encoding = rest;
        }
        Ok(())
    }

    fn value(&mut self, encoding: &'a [u8], depth: usize) -> Result<Value, DecodeError> {
        if depth > MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }
        Ok(match encoding {
            b"c" => Value::Integer((self.byte()? as i8).into()),
            b"C" => Value::Integer(self.byte()?.into()),
            b"s" | b"i" | b"l" | b"q" | b"S" | b"I" | b"L" | b"Q" => {
                let head = self.byte()?;
                Value::Integer(self.integer(head, encoding[0].is_ascii_lowercase())?)
            }
            b"f" => match self.byte()? {
                FLOAT => Value::Float(f32::from_le_bytes(self.array()?).into()),
                head => Value::Float(self.integer(head, true)? as f64),
            },
            b"d" => match self.byte()? {
                FLOAT => Value::Float(f64::from_le_bytes(self.array()?)),
                head => Value::Float(self.integer(head, true)? as f64),
            },
            b"+" => match self.byte()? {
                NIL => Value::Nil,
                head => {
                    let bytes = self.unshared(head)?;
                    Value::String(self.string(bytes)?)
                }
            },
            b"%" | b":" => {
                let head = self.byte()?;
                match self.shared(head)? {
                    None => Value::Nil,
                    Some(bytes) => Value::String(self.string(bytes)?),
                }
            }
            b"*" => self.c_string()?,
            b"#" => {
                let head = self.byte()?;
                self.class(head)?.map_or(Value::Nil, Value::String)
            }
            b"@" => self.object(depth)?,
            [b'[', inner @ .., b']'] => {
                let digits = inner
                    .iter()
                    .take_while(|byte| byte.is_ascii_digit())
                    .count();
                let (count, element) = inner.split_at(digits);
                let count: usize = std::str::from_utf8(count)
                    .ok()
                    .and_then(|count| count.parse().ok())
                    .ok_or(DecodeError::Malformed)?;
                if type_len(element)? != element.len() {
                    return Err(DecodeError::Malformed);
                }
                if matches!(element, b"c" | b"C") {
                    return Ok(Value::Data(self.take(count)?.to_vec()));
                }
                let mut items = Vec::new();
                for _ in 0..count {
                    let start = self.position;
                    items.push(self.value(element, depth + 1)?);
                    if self.position == start {
                        return Err(DecodeError::Malformed);
                    }
                }
                Value::Array(items)
            }
            [b'{', inner @ .., b'}'] => {
                let fields = match inner.iter().position(|byte| *byte == b'=') {
                    Some(equals) => &inner[equals + 1..],
                    None => inner,
                };
                let mut items = Vec::new();
                self.values(fields, depth + 1, &mut items)?;
                Value::Array(items)
            }
            _ => return Err(DecodeError::Malformed),
        })
    }
}

fn type_len(encoding: &[u8]) -> Result<usize, DecodeError> {
    let mut open = 0usize;
    for (index, byte) in encoding.iter().enumerate() {
        match byte {
            b'[' | b'{' => open += 1,
            b']' | b'}' => open = open.checked_sub(1).ok_or(DecodeError::Malformed)?,
            _ => {}
        }
        if open == 0 {
            return Ok(index + 1);
        }
    }
    Err(DecodeError::Malformed)
}

fn interpret(class: String, fields: Vec<Value>) -> Result<Value, DecodeError> {
    let malformed = Err(DecodeError::Malformed);
    match class.as_str() {
        "NSString" | "NSMutableString" => match <[Value; 1]>::try_from(fields) {
            Ok([text @ Value::String(_)]) => Ok(text),
            _ => malformed,
        },
        "NSNumber" => match <[Value; 2]>::try_from(fields) {
            Ok(
                [
                    Value::String(_),
                    number @ (Value::Integer(_) | Value::Float(_)),
                ],
            ) => Ok(number),
            _ => malformed,
        },
        "NSData" | "NSMutableData" => match <[Value; 2]>::try_from(fields) {
            Ok([Value::Integer(len), Value::Data(bytes)])
                if usize::try_from(len) == Ok(bytes.len()) =>
            {
                Ok(Value::Data(bytes))
            }
            _ => malformed,
        },
        "NSArray" | "NSMutableArray" => {
            let items = counted(fields, 1)?;
            Ok(Value::Array(items))
        }
        "NSDictionary" | "NSMutableDictionary" => {
            let mut items = counted(fields, 2)?.into_iter();
            let mut pairs = Vec::new();
            while let (Some(key), Some(value)) = (items.next(), items.next()) {
                let Value::String(key) = key else {
                    return malformed;
                };
                pairs.push((key, value));
            }
            Ok(Value::Dictionary(pairs))
        }
        _ => Ok(Value::Object { class, fields }),
    }
}

fn counted(fields: Vec<Value>, per_item: usize) -> Result<Vec<Value>, DecodeError> {
    let mut fields = fields.into_iter();
    let Some(Value::Integer(count)) = fields.next() else {
        return Err(DecodeError::Malformed);
    };
    let items: Vec<Value> = fields.collect();
    match usize::try_from(count)
        .ok()
        .and_then(|count| count.checked_mul(per_item))
    {
        Some(expected) if expected == items.len() => Ok(items),
        _ => Err(DecodeError::Malformed),
    }
}

fn weight(value: &Value) -> usize {
    1 + match value {
        Value::Nil | Value::Integer(_) | Value::Float(_) => 0,
        Value::String(text) => text.len(),
        Value::Data(bytes) => bytes.len(),
        Value::Array(items) => items.iter().map(weight).sum(),
        Value::Dictionary(pairs) => pairs
            .iter()
            .map(|(key, value)| key.len() + weight(value))
            .sum(),
        Value::Object { class, fields } => class.len() + fields.iter().map(weight).sum::<usize>(),
    }
}

fn spend(budget: &mut usize, amount: usize) -> Result<(), DecodeError> {
    *budget = budget.checked_sub(amount).ok_or(DecodeError::TooLarge)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: u8 = 0x84;
    const NIL: u8 = 0x85;
    const END: u8 = 0x86;

    fn int(n: i64) -> Vec<u8> {
        if (-110..=127).contains(&n) {
            vec![n as u8]
        } else if let Ok(n) = i16::try_from(n) {
            [&[0x81][..], &n.to_le_bytes()].concat()
        } else {
            [&[0x82][..], &(n as i32).to_le_bytes()].concat()
        }
    }

    fn reference(index: i64) -> Vec<u8> {
        int(index - 110)
    }

    fn unshared(bytes: &[u8]) -> Vec<u8> {
        [int(bytes.len() as i64), bytes.to_vec()].concat()
    }

    fn shared(text: &str) -> Vec<u8> {
        [vec![NEW], unshared(text.as_bytes())].concat()
    }

    fn class(names: &[&str], superclass: Vec<u8>) -> Vec<u8> {
        let mut bytes: Vec<u8> = names
            .iter()
            .flat_map(|name| [vec![NEW], shared(name), int(0)].concat())
            .collect();
        bytes.extend(superclass);
        bytes
    }

    fn root(name: &str) -> Vec<u8> {
        class(&[name, "NSObject"], vec![NIL])
    }

    fn group(encoding: Vec<u8>, values: &[Vec<u8>]) -> Vec<u8> {
        [encoding, values.concat()].concat()
    }

    fn object(class: Vec<u8>, groups: &[Vec<u8>]) -> Vec<u8> {
        [vec![NEW], class, groups.concat(), vec![END]].concat()
    }

    fn nsstring(text: &str) -> Vec<u8> {
        object(
            root("NSString"),
            &[group(shared("+"), &[unshared(text.as_bytes())])],
        )
    }

    fn nsnumber(n: i64) -> Vec<u8> {
        object(
            class(&["NSNumber", "NSValue", "NSObject"], vec![NIL]),
            &[
                group(shared("*"), &[[vec![NEW], shared("q")].concat()]),
                group(shared("q"), &[int(n)]),
            ],
        )
    }

    fn dictionary(pairs: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut groups = vec![group(shared("i"), &[int(pairs.len() as i64)])];
        for (key, value) in pairs {
            groups.push(group(shared("@"), std::slice::from_ref(key)));
            groups.push(group(shared("@"), std::slice::from_ref(value)));
        }
        object(root("NSDictionary"), &groups)
    }

    fn run(id: i64, utf16_len: i64, attributes: Option<Vec<u8>>) -> Vec<u8> {
        let range = group(shared("iI"), &[int(id), int(utf16_len)]);
        match attributes {
            Some(attributes) => [range, group(shared("@"), &[attributes])].concat(),
            None => range,
        }
    }

    fn blob(string: Vec<u8>, runs: &[Vec<u8>]) -> Vec<u8> {
        let mut groups = vec![group(shared("@"), &[string])];
        groups.extend_from_slice(runs);
        [
            b"\x04\x0bstreamtyped\x81\xe8\x03".to_vec(),
            group(
                shared("@"),
                &[object(root("NSMutableAttributedString"), &groups)],
            ),
        ]
        .concat()
    }

    fn part(index: i64) -> Vec<u8> {
        dictionary(&[(nsstring("__kIMMessagePartAttributeName"), nsnumber(index))])
    }

    fn part_attributes(index: i64) -> Vec<(String, Value)> {
        vec![(
            "__kIMMessagePartAttributeName".to_owned(),
            Value::Integer(index),
        )]
    }

    fn assert_runs_cover_text(decoded: &AttributedString) {
        let total: usize = decoded.runs.iter().map(|run| run.utf16_len).sum();
        assert_eq!(total, decoded.text.encode_utf16().count());
    }

    #[test]
    fn decodes_ascii_text_with_one_run() {
        let decoded = decode(&blob(nsstring("hello"), &[run(1, 5, Some(part(0)))])).unwrap();
        assert_eq!(
            decoded,
            AttributedString {
                text: "hello".to_owned(),
                runs: vec![Run {
                    utf16_len: 5,
                    attributes: part_attributes(0),
                }],
            }
        );
        assert_runs_cover_text(&decoded);
    }

    #[test]
    fn counts_run_length_in_utf16_units() {
        let text = "안녕 😀";
        assert_eq!(text.chars().count(), 4);
        let decoded = decode(&blob(nsstring(text), &[run(1, 5, Some(part(0)))])).unwrap();
        assert_eq!(decoded.text, text);
        assert_eq!(decoded.runs.len(), 1);
        assert_eq!(decoded.runs[0].utf16_len, 5);
        assert_runs_cover_text(&decoded);
    }

    #[test]
    fn decodes_empty_text_without_runs() {
        let decoded = decode(&blob(nsstring(""), &[])).unwrap();
        assert_eq!(
            decoded,
            AttributedString {
                text: String::new(),
                runs: vec![],
            }
        );
    }

    #[test]
    fn keeps_runs_in_order_and_reuses_attributes_by_id() {
        let mention = dictionary(&[
            (nsstring("__kIMMessagePartAttributeName"), nsnumber(0)),
            (nsstring("__kIMMentionConfirmedMention"), nsstring("x")),
        ]);
        let decoded = decode(&blob(
            nsstring("hi bob hi"),
            &[
                run(1, 3, Some(part(0))),
                run(2, 3, Some(mention)),
                run(1, 3, None),
            ],
        ))
        .unwrap();
        let mention_attributes = vec![
            (
                "__kIMMessagePartAttributeName".to_owned(),
                Value::Integer(0),
            ),
            (
                "__kIMMentionConfirmedMention".to_owned(),
                Value::String("x".to_owned()),
            ),
        ];
        assert_eq!(
            decoded.runs,
            vec![
                Run {
                    utf16_len: 3,
                    attributes: part_attributes(0),
                },
                Run {
                    utf16_len: 3,
                    attributes: mention_attributes,
                },
                Run {
                    utf16_len: 3,
                    attributes: part_attributes(0),
                },
            ]
        );
        assert_runs_cover_text(&decoded);
    }

    #[test]
    fn decodes_nested_dictionary_data_and_unknown_object() {
        let data = object(
            root("NSData"),
            &[
                group(shared("i"), &[int(3)]),
                group(shared("[3c]"), &[vec![1, 2, 0xff]]),
            ],
        );
        let url = object(
            root("NSURL"),
            &[
                group(shared("c"), &[vec![0]]),
                group(shared("@"), &[nsstring("https://example.com")]),
            ],
        );
        let array = object(
            root("NSArray"),
            &[
                group(shared("i"), &[int(2)]),
                group(shared("@"), &[nsnumber(-300)]),
                group(shared("@"), &[vec![NIL]]),
            ],
        );
        let float = object(
            class(&["NSNumber", "NSValue", "NSObject"], vec![NIL]),
            &[
                group(shared("*"), &[[vec![NEW], shared("d")].concat()]),
                group(
                    shared("d"),
                    &[[&[0x83][..], &1.5f64.to_le_bytes()].concat()],
                ),
            ],
        );
        let inner = dictionary(&[
            (nsstring("data"), data),
            (nsstring("list"), array),
            (nsstring("ratio"), float),
        ]);
        let attributes = dictionary(&[(nsstring("inner"), inner), (nsstring("NSLink"), url)]);
        let decoded = decode(&blob(nsstring("link"), &[run(1, 4, Some(attributes))])).unwrap();
        let string = |text: &str| Value::String(text.to_owned());
        assert_eq!(
            decoded.runs,
            vec![Run {
                utf16_len: 4,
                attributes: vec![
                    (
                        "inner".to_owned(),
                        Value::Dictionary(vec![
                            ("data".to_owned(), Value::Data(vec![1, 2, 0xff])),
                            (
                                "list".to_owned(),
                                Value::Array(vec![Value::Integer(-300), Value::Nil]),
                            ),
                            ("ratio".to_owned(), Value::Float(1.5)),
                        ]),
                    ),
                    (
                        "NSLink".to_owned(),
                        Value::Object {
                            class: "NSURL".to_owned(),
                            fields: vec![Value::Integer(0), string("https://example.com")],
                        },
                    ),
                ],
            }]
        );
    }

    #[test]
    fn follows_references_to_seen_strings_classes_and_objects() {
        let key = "__kIMMessagePartAttributeName";
        let first = dictionary(&[(nsstring(key), nsnumber(0))]);
        let nsstring_class = 4;
        let nsobject_class = 2;
        let key_object = 9;
        let encoding_at = 0;
        let second = object(
            class(&["NSDictionary"], reference(nsobject_class)),
            &[
                group(shared("i"), &[int(2)]),
                group(reference(encoding_at), &[reference(key_object)]),
                group(reference(encoding_at), &[nsnumber(1)]),
                group(
                    reference(encoding_at),
                    &[[
                        vec![NEW],
                        reference(nsstring_class),
                        group(shared("+"), &[unshared(b"other")]),
                        vec![END],
                    ]
                    .concat()],
                ),
                group(reference(encoding_at), &[reference(key_object)]),
            ],
        );
        let decoded = decode(&blob(
            nsstring("abcd"),
            &[run(1, 2, Some(first)), run(2, 2, Some(second))],
        ))
        .unwrap();
        assert_eq!(decoded.runs[0].attributes, part_attributes(0));
        assert_eq!(
            decoded.runs[1].attributes,
            vec![
                (key.to_owned(), Value::Integer(1)),
                ("other".to_owned(), Value::String(key.to_owned())),
            ]
        );
    }

    #[test]
    fn rejects_dictionary_with_non_string_key() {
        let attributes = dictionary(&[(nsnumber(7), nsnumber(0))]);
        assert_eq!(
            decode(&blob(nsstring("a"), &[run(1, 1, Some(attributes))])),
            Err(DecodeError::Malformed)
        );
    }

    #[test]
    fn rejects_reference_past_the_table() {
        let string = [vec![NEW], reference(50), vec![END]].concat();
        assert_eq!(decode(&blob(string, &[])), Err(DecodeError::BadReference));
    }

    #[test]
    fn rejects_runs_that_do_not_cover_the_text() {
        for runs in [
            vec![run(1, 4, Some(part(0)))],
            vec![run(1, 6, Some(part(0)))],
            vec![],
        ] {
            assert_eq!(
                decode(&blob(nsstring("hello"), &runs)),
                Err(DecodeError::Malformed)
            );
        }
    }

    #[test]
    fn rejects_new_id_without_attributes() {
        assert_eq!(
            decode(&blob(nsstring("hello"), &[run(1, 5, None)])),
            Err(DecodeError::Malformed)
        );
    }

    #[test]
    fn rejects_other_formats() {
        for bytes in [
            &b""[..],
            b"\x04\x0btypedstream\x81\xe8\x03",
            b"\x03\x0bstreamtyped\x81\xe8\x03",
            b"bplist00",
        ] {
            assert!(decode(bytes).is_err(), "{bytes:?}");
        }
        assert_eq!(decode(b"bplist00"), Err(DecodeError::NotTypedstream));
    }

    #[test]
    fn rejects_trailing_bytes() {
        let mut bytes = blob(nsstring("hi"), &[run(1, 2, Some(part(0)))]);
        bytes.push(0);
        assert_eq!(decode(&bytes), Err(DecodeError::Malformed));
    }

    #[test]
    fn every_truncation_is_an_error() {
        let bytes = blob(
            nsstring("안녕 😀"),
            &[run(1, 3, Some(part(0))), run(2, 2, Some(part(1)))],
        );
        assert!(decode(&bytes).is_ok());
        for end in 0..bytes.len() {
            assert!(decode(&bytes[..end]).is_err(), "{end}");
        }
        assert_eq!(
            decode(&bytes[..bytes.len() - 1]),
            Err(DecodeError::Truncated)
        );
    }

    #[test]
    fn corrupted_bytes_never_panic() {
        let bytes = blob(
            nsstring("hi there"),
            &[run(1, 3, Some(part(0))), run(2, 5, Some(part(1)))],
        );
        for index in 0..bytes.len() {
            for replacement in [
                0x00, 0x7f, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x92, 0xff,
            ] {
                let mut corrupt = bytes.clone();
                corrupt[index] = replacement;
                let _ = decode(&corrupt);
            }
        }
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..2000 {
            let garbage: Vec<u8> = (0..64)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state as u8
                })
                .collect();
            let mut prefixed = b"\x04\x0bstreamtyped\x81\xe8\x03\x84\x01@".to_vec();
            prefixed.extend(&garbage);
            assert!(decode(&prefixed).is_err());
            assert!(decode(&garbage).is_err());
        }
    }

    #[test]
    fn rejects_deep_nesting() {
        let mut value = vec![NIL];
        for _ in 0..200 {
            value = object(
                root("NSArray"),
                &[group(shared("i"), &[int(1)]), group(shared("@"), &[value])],
            );
        }
        let attributes = dictionary(&[(nsstring("deep"), value)]);
        assert_eq!(
            decode(&blob(nsstring("a"), &[run(1, 1, Some(attributes))])),
            Err(DecodeError::TooDeep)
        );
        let encoding = format!("{}c{}", "[1".repeat(200), "]".repeat(200));
        let string = object(root("NSString"), &[group(shared(&encoding), &[vec![0]])]);
        assert_eq!(decode(&blob(string, &[])), Err(DecodeError::TooDeep));
    }

    #[test]
    fn rejects_exponential_expansion_through_references() {
        let nsobject_class = 2;
        let first_array = 15;
        let nsarray_class = 16;
        let seed = 17;
        let mut arrays = vec![object(
            class(&["NSArray"], reference(nsobject_class)),
            &[
                group(shared("i"), &[int(2)]),
                group(shared("@"), &[nsstring("seed")]),
                group(shared("@"), &[reference(seed)]),
            ],
        )];
        let doubling = seed + 3;
        for index in doubling..doubling + 40 {
            let previous = if index == doubling {
                first_array
            } else {
                index - 1
            };
            arrays.push(object(
                reference(nsarray_class),
                &[
                    group(shared("i"), &[int(2)]),
                    group(shared("@"), &[reference(previous)]),
                    group(shared("@"), &[reference(previous)]),
                ],
            ));
        }
        let groups: Vec<Vec<u8>> = arrays
            .into_iter()
            .map(|array| group(shared("@"), &[array]))
            .collect();
        let bomb = object(root("Bomb"), &groups);
        let attributes = dictionary(&[(nsstring("bomb"), bomb)]);
        assert_eq!(
            decode(&blob(nsstring("a"), &[run(1, 1, Some(attributes))])),
            Err(DecodeError::TooLarge)
        );
    }
}
