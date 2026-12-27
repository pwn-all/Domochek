//! GigaAM in plain Rust: a recording becomes a picture of its sounds, and the model says for every 40 ms of it which letter it hears.
use super::RATE;
use anyhow::{Context, Result};
use std::{path::Path, sync::Arc};
use tract_onnx::{
    pb::{AttributeProto, GraphProto, NodeProto, TensorProto, attribute_proto::AttributeType},
    prelude::*,
};

const MELS: usize = 64;
const WINDOW: usize = 320;
const HOP: usize = 160;
/// Silence on both sides: a word that begins with the recording loses its first letter otherwise.
const PAD: usize = RATE / 5;
/// Below this nobody has spoken, and a model would make something up.
const QUIET: f32 = 0.004;
/// Recordings are filled up to 32·n − 3 steps: the model halves their number again and again, and only when nothing is left over
/// does tract accept a length that is not known beforehand.
const STRIDE: usize = 32;
/// What the models were taught to take for silence.
const FLOOR: f64 = 1e-9;

pub struct Model {
    plan: Arc<TypedRunnableModel>,
    output: usize,
    letters: Vec<char>,
}

impl Model {
    /// Takes seconds, nearly all of them for rearranging the model.
    pub fn load(file: &Path, output: usize, letters: &str) -> Result<Self> {
        // The declared shapes name the number of recordings, and tract cannot match a name with one.
        let onnx = tract_onnx::onnx().with_ignore_output_shapes(true).with_ignore_value_info(true);
        let mut written = onnx.proto_model_for_path(file)?;
        rewrite(written.graph.as_mut().context("this is not a model")?);
        let mut model = onnx.model_for_proto_model(&written)?;
        drop(written);
        let steps = model.symbols.sym("S").to_dim() * STRIDE - 3;
        model.set_input_fact(0, f32::fact([1.to_dim(), MELS.to_dim(), steps]).into())?;
        model.set_input_fact(1, i64::fact([1]).into())?;
        Ok(Self { plan: model.into_optimized()?.into_runnable()?, output, letters: letters.chars().collect() })
    }

    pub fn words(&self, sound: &[f32]) -> Result<String> {
        let loud = |part: &[f32]| (part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32).sqrt();
        if !sound.chunks(RATE / 10).any(|part| loud(part) > QUIET) {
            return Ok(String::new());
        }
        let (steps, mel) = log_mel(&[&[0.; PAD][..], sound, &[0.; PAD]].concat());
        let wide = (steps + 3).next_multiple_of(STRIDE) - 3;
        let input = tract_ndarray::Array3::from_shape_fn((1, MELS, wide), |(_, m, t)| if t < steps { mel[m * steps + t] } else { FLOOR.ln() as f32 });
        let out = self.plan.run(tvec![input.into_tensor().into(), tensor1(&[steps as i64]).into()])?;
        let out = out.get(self.output).context("this is not the model that was meant")?.to_plain_array_view::<f32>()?;
        let heard = out.into_dimensionality::<tract_ndarray::Ix3>()?.index_axis_move(tract_ndarray::Axis(0), 0);
        // One answer stands for four steps; the rest is filling.
        let best = heard
            .outer_iter()
            .take(steps.div_ceil(4))
            .map(|answer| answer.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(self.letters.len(), |(i, _)| i));
        let text = spell(best, &self.letters);
        // In noise the model hears nothing, or a stray letter.
        Ok(if text.chars().filter(|c| c.is_alphabetic()).count() > 1 { text } else { String::new() })
    }
}

/// A sound that lasts is one letter, unless “nothing new” stands between two.
fn spell(best: impl Iterator<Item = usize>, letters: &[char]) -> String {
    let (mut text, mut last) = (String::new(), letters.len());
    for i in best {
        if i != last {
            text.extend(letters.get(i));
        }
        last = i;
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 20 ms Hann windows every 10 ms, 64 HTK mel bands of their power, as logarithms.
fn log_mel(sound: &[f32]) -> (usize, Vec<f32>) {
    use std::f64::consts::PI;
    let turn = |i: usize| 2.0 * PI * i as f64 / WINDOW as f64;
    let hann: Vec<f64> = (0..WINDOW).map(|i| 0.5 - 0.5 * turn(i).cos()).collect();
    let circle: Vec<(f64, f64)> = (0..WINDOW).map(|i| turn(i).sin_cos()).collect();
    let bins = WINDOW / 2 + 1;
    let top = 2595.0 * (1.0 + RATE as f64 / 2.0 / 700.0).log10();
    // The corners of the bands, counted in bins.
    let at: Vec<f64> =
        (0..MELS + 2).map(|i| 700.0 * (10f64.powf(top * i as f64 / (MELS + 1) as f64 / 2595.0) - 1.0) * WINDOW as f64 / RATE as f64).collect();
    let steps = sound.len().saturating_sub(WINDOW) / HOP + 1;
    let mut out = vec![0f32; MELS * steps];
    for t in 0..steps {
        let frame: Vec<f64> = hann.iter().enumerate().map(|(i, h)| sound.get(t * HOP + i).map_or(0.0, |x| *x as f64 * h)).collect();
        // shortcut: a plain Fourier sum, about a tenth of the whole time; take an FFT once models get faster.
        let power: Vec<f64> = (0..bins)
            .map(|k| {
                let (re, im) = frame.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, x)| {
                    let (s, c) = circle[i * k % WINDOW];
                    (re + x * c, im + x * s)
                });
                re * re + im * im
            })
            .collect();
        for m in 0..MELS {
            let (low, mid, high) = (at[m], at[m + 1], at[m + 2]);
            let band = power.iter().enumerate().map(|(k, p)| p * ((k as f64 - low) / (mid - low)).min((high - k as f64) / (high - mid)).max(0.0));
            out[m * steps + t] = band.sum::<f64>().clamp(FLOOR, 1e9).ln() as f32;
        }
    }
    (steps, out)
}

fn node(op: &str, input: &str, output: &str, attribute: Vec<AttributeProto>) -> NodeProto {
    NodeProto {
        op_type: op.into(),
        name: format!("{output}_{op}"),
        input: vec![input.into()],
        output: vec![output.into()],
        attribute,
        ..Default::default()
    }
}

/// The model has five nodes that tract 0.23 cannot run while the length is open: two compare a yes or no with “yes”, three take
/// every second element of a mask. The same is said in words it knows.
fn rewrite(graph: &mut GraphProto) {
    let whole = |name: &str| {
        let t = graph.initializer.iter().find(|t| t.name == name)?;
        (t.data_type == 7).then(|| t.raw_data[..].try_into().ok().map(i64::from_le_bytes)).flatten()
    };
    let yes: Vec<String> = graph.initializer.iter().filter(|t| t.data_type == 9 && t.raw_data[..] == [1]).map(|t| t.name.clone()).collect();
    let turned = || vec![AttributeProto { name: "perm".into(), r#type: AttributeType::Ints as i32, ints: vec![1, 0], ..Default::default() }];
    let second = || vec![AttributeProto { name: "axis".into(), r#type: AttributeType::Int as i32, i: 2, ..Default::default() }];
    let mut nodes = vec![];
    for n in &graph.node {
        let Some(out) = n.output.first() else { continue };
        if n.op_type == "Equal" && n.input.get(1).is_some_and(|i| yes.contains(i)) {
            nodes.push(node("Identity", &n.input[0], out, vec![]));
        } else if n.op_type == "Slice" && n.input.len() == 5 && whole(&n.input[4]) == Some(2) && whole(&n.input[1]) == Some(0) {
            // The length is always even: cut into pairs, take the first of each. Rows are done as columns, lying down.
            let rows = whole(&n.input[3]) == Some(0);
            let (lying, pairs, firsts) = (format!("{out}_a"), format!("{out}_b"), format!("{out}_c"));
            if rows {
                nodes.push(node("Transpose", &n.input[0], &lying, turned()));
            }
            let from = if rows { lying } else { n.input[0].clone() };
            nodes.push(NodeProto { input: vec![from, "in_pairs".into()], ..node("Reshape", "", &pairs, vec![]) });
            nodes.push(NodeProto { input: vec![pairs, "first".into()], ..node("Gather", "", if rows { &firsts } else { out }, second()) });
            if rows {
                nodes.push(node("Transpose", &firsts, out, turned()));
            }
        } else {
            nodes.push(n.clone());
        }
    }
    graph.node = nodes;
    for (name, dims, value) in [("in_pairs", vec![3], vec![0i64, -1, 2]), ("first", vec![], vec![0])] {
        let raw_data = value.iter().flat_map(|v| v.to_le_bytes()).collect();
        graph.initializer.push(TensorProto { name: name.into(), data_type: 7, dims, raw_data, ..Default::default() });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn a_sound_that_lasts_is_one_letter() {
        let letters: Vec<char> = " абв".chars().collect();
        assert_eq!(spell([4, 1, 1, 4, 1, 0, 0, 4, 0, 2, 4, 4, 3, 3].into_iter(), &letters), "аа бв");
        assert_eq!(spell([4, 4].into_iter(), &letters), "");
    }

    fn tone(hz: f32) -> Vec<f32> {
        (0..RATE / 10).map(|i| (i as f32 * hz * 2.0 * std::f32::consts::PI / RATE as f32).sin() * 0.5).collect()
    }

    #[test]
    fn a_tone_lands_in_its_band() {
        let loudest = |hz| {
            let (frames, mel) = log_mel(&tone(hz));
            assert_eq!((frames, mel.len()), (9, 9 * MELS));
            (0..MELS).max_by(|a, b| mel[a * frames + 4].total_cmp(&mel[b * frames + 4])).unwrap()
        };
        // 1000 Hz is 1000 mel out of 2840, in 65 steps.
        assert_eq!((loudest(1000.0), loudest(4000.0)), (22, 48));
        assert!(log_mel(&[]).1.iter().all(|v| v.is_finite()));
    }

    /// Hears an “a” in a tone of 1000 Hz and a “b” in one of 4000 Hz, by way of all the nodes that have to be said in other words.
    pub fn listener() -> Vec<u8> {
        use crate::models::tiny::*;
        let nodes = [
            node("Gather", &["x", "bands"], "two", &[("axis", &[1])]),
            node("Squeeze", &["two", "zero"], "flat", &[]),
            node("Pad", &["flat", "more", "silence"], "even", &[]),
            node("Slice", &["even", "zero", "end", "one", "step"], "half", &[]),
            node("Transpose", &["half"], "lying", &[("perm", &[1, 0])]),
            node("Slice", &["lying", "zero", "end", "zero", "step"], "quarter", &[]),
            node("Greater", &["quarter", "loud"], "heard", &[]),
            node("Equal", &["heard", "yes"], "sure", &[]),
            node("Cast", &["sure"], "one_or_none", &[("to", &[1])]),
            node("MatMul", &["one_or_none", "letters"], "votes", &[]),
            node("Add", &["votes", "nothing_new"], "each", &[]),
            node("Unsqueeze", &["each", "zero"], "out", &[]),
        ];
        let tensors = [
            whole("bands", &[2], &[22, 48]),
            whole("zero", &[1], &[0]),
            whole("one", &[1], &[1]),
            whole("step", &[1], &[2]),
            whole("end", &[1], &[i64::MAX]),
            whole("more", &[4], &[0, 0, 0, 3]),
            floats("silence", &[], &[-20.0]),
            floats("loud", &[], &[3.0]),
            yes("yes"),
            // A space, a, b, and nothing new.
            floats("letters", &[2, 4], &[0., 1., 0., 0., 0., 0., 1., 0.]),
            floats("nothing_new", &[4], &[0., 0., 0., 0.5]),
        ];
        model(&[("x", 1, &[]), ("length", 7, &[1])], &nodes, &tensors, &["out"])
    }
    /// The recording of a word in this model's language.
    pub fn said(word: &str) -> Vec<f32> {
        let sound = |letter| match letter {
            'a' => tone(1000.0),
            'b' => tone(4000.0),
            _ => vec![0.; RATE / 10],
        };
        word.chars().flat_map(sound).collect()
    }

    #[test]
    fn a_recording_becomes_letters() {
        let file = std::env::temp_dir().join(format!("domochek-listener-{}.onnx", crate::hub::new_id()));
        std::fs::write(&file, listener()).unwrap();
        let model = Model::load(&file, 0, " ab").unwrap();
        assert_eq!(model.words(&said("aaa-a-bb")).unwrap(), "aab");
        assert_eq!(model.words(&said("bb-aaaa-bbb-a---")).unwrap(), "baba", "of any length");
        assert_eq!(model.words(&said("-aa-")).unwrap(), "", "a stray letter is noise");
        assert_eq!(model.words(&said("-----")).unwrap(), "", "nobody has spoken");
        let other = Model::load(&file, 1, " ab").unwrap();
        assert_eq!(other.words(&said("ab")).unwrap_err().to_string(), "this is not the model that was meant");
        std::fs::write(&file, "").unwrap();
        assert_eq!(Model::load(&file, 0, " ab").err().unwrap().to_string(), "this is not a model");
        std::fs::remove_file(file).unwrap();
    }
}
