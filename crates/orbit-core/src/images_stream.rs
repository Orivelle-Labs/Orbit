//! Bounded Images SSE reader. Previews are ephemeral. Complete final frames can
//! be saved independently, without claiming anything about missing results.
use crate::{
    dto::ImageParameters,
    error::{Result, fail},
    images::MAX_RESPONSE_BYTES,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    b64_json: String,
    created_at: u64,
    partial_image_index: Option<u8>,
    background: Option<String>,
    quality: Option<String>,
    size: Option<String>,
    output_format: Option<String>,
    model: Option<String>,
}
pub struct Preview {
    pub payload: Vec<u8>,
    pub index: u8,
}
pub struct ImageStream {
    buffer: Vec<u8>,
    scanned: usize,
    data: Vec<u8>,
    name: String,
    total: u64,
    expected: usize,
    partials: u8,
    preview_groups: usize,
    next: u8,
    prefix: &'static str,
    completed: Vec<Value>,
    metadata: Option<Value>,
    done: bool,
}
impl ImageStream {
    pub fn new(parameters: &ImageParameters, edit: bool) -> Self {
        Self {
            buffer: vec![],
            scanned: 0,
            data: vec![],
            name: String::new(),
            total: 0,
            expected: parameters.n.unwrap_or(1) as usize,
            partials: parameters.partial_images.unwrap_or(0),
            preview_groups: 0,
            next: 0,
            prefix: if edit {
                "image_edit"
            } else {
                "image_generation"
            },
            completed: vec![],
            metadata: None,
            done: false,
        }
    }
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Preview>> {
        self.total = self
            .total
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| fail("response_too_large"))?;
        if self.total > MAX_RESPONSE_BYTES {
            return Err(fail("response_too_large"));
        }
        self.buffer.extend_from_slice(chunk);
        let mut out = vec![];
        let mut start = 0;
        for end in self.scanned..self.buffer.len() {
            if self.buffer[end] != b'\n' {
                continue;
            }
            let line = self.buffer[start..end]
                .strip_suffix(b"\r")
                .unwrap_or(&self.buffer[start..end])
                .to_vec();
            if line.is_empty() {
                if let Some(preview) = self.dispatch()? {
                    out.push(preview);
                }
            } else if !line.starts_with(b":")
                && let Some(split) = line.iter().position(|c| *c == b':')
            {
                let key = &line[..split];
                let value = line[split + 1..]
                    .strip_prefix(b" ")
                    .unwrap_or(&line[split + 1..]);
                if key == b"event" {
                    if !self.name.is_empty() {
                        return Err(fail("invalid_image_response"));
                    }
                    self.name = String::from_utf8(value.to_vec())
                        .map_err(|_| fail("invalid_image_response"))?;
                } else if key == b"data" {
                    if !self.data.is_empty() {
                        self.data.push(b'\n');
                    }
                    self.data.extend_from_slice(value);
                }
            }
            start = end + 1;
        }
        if start > 0 {
            self.buffer.drain(..start);
        }
        self.scanned = self.buffer.len();
        Ok(out)
    }
    fn dispatch(&mut self) -> Result<Option<Preview>> {
        if self.data.is_empty() {
            self.name.clear();
            return Ok(None);
        }
        let data = std::mem::take(&mut self.data);
        let name = std::mem::take(&mut self.name);
        if data == b"[DONE]" {
            if self.completed.is_empty() || self.completed.len() > self.expected || self.done {
                return Err(fail("image_response_incomplete"));
            }
            self.done = true;
            return Ok(None);
        }
        if self.done || self.completed.len() >= self.expected {
            return Err(fail("invalid_image_response"));
        }
        if let Ok(value) = serde_json::from_slice::<Value>(&data)
            && (name == "error" || value.get("error").is_some())
        {
            return Err(crate::images::generation_failure(502, &data));
        }
        let event: Event =
            serde_json::from_slice(&data).map_err(|_| fail("invalid_image_response"))?;
        if !name.is_empty() && name != event.kind {
            return Err(fail("invalid_image_response"));
        }
        let partial = event.kind == format!("{}.partial_image", self.prefix);
        if !partial && event.kind != format!("{}.completed", self.prefix) {
            return Err(fail("invalid_image_response"));
        }
        let index = if partial {
            let index = event
                .partial_image_index
                .ok_or_else(|| fail("invalid_image_response"))?;
            if index >= self.partials {
                return Err(fail("invalid_image_response"));
            }
            if index == 0 {
                // Edge stages the complete result set before publishing final
                // frames. Previews for the next image can therefore precede
                // the previous image's terminal. Each group still starts at
                // zero, stays ordered and consumes one declared image slot.
                if self.preview_groups >= self.expected {
                    return Err(fail("invalid_image_response"));
                }
                self.preview_groups += 1;
                self.next = 0;
            }
            if index != self.next {
                return Err(fail("invalid_image_response"));
            }
            self.next += 1;
            index
        } else {
            if event.partial_image_index.is_some() {
                return Err(fail("invalid_image_response"));
            }
            0
        };
        let mut payload = json!({"created":event.created_at,"data":[{"b64_json":event.b64_json}],"background":event.background,"quality":event.quality,"size":event.size,"output_format":event.output_format,"model":event.model});
        // A null optional field is omitted to retain the existing result parser.
        payload.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        if partial {
            return Ok(Some(Preview {
                payload: serde_json::to_vec(&payload)
                    .map_err(|_| fail("invalid_image_response"))?,
                index,
            }));
        }
        self.completed.push(payload["data"][0].take());
        payload.as_object_mut().unwrap().remove("data");
        self.metadata = Some(payload);
        self.next = 0;
        Ok(None)
    }
    pub fn finish(&mut self) -> Result<Vec<u8>> {
        if !self.buffer.is_empty() || !self.data.is_empty() {
            return Err(fail("image_response_incomplete"));
        }
        if self.completed.is_empty()
            || self.completed.len() > self.expected
            || self.expected == 0
            || self.expected > 10
            || self.completed.len() < self.expected && !self.done
        {
            return Err(fail("image_response_incomplete"));
        }
        self.completed_result()
    }
    /// Called only after an observed successful HTTP response is interrupted.
    /// Completed frames remain artifacts; unobserved slots stay unconfirmed.
    pub fn completed_result(&mut self) -> Result<Vec<u8>> {
        if self.completed.is_empty()
            || self.completed.len() > self.expected
            || self.expected == 0
            || self.expected > 10
        {
            return Err(fail("image_response_incomplete"));
        }
        let mut payload = self
            .metadata
            .take()
            .ok_or_else(|| fail("image_response_incomplete"))?;
        payload["data"] = Value::Array(std::mem::take(&mut self.completed));
        serde_json::to_vec(&payload).map_err(|_| fail("invalid_image_response"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(kind: &str, partial: bool) -> Vec<u8> {
        let mut value = json!({"type":format!("image_generation.{kind}"),"created_at":1,"b64_json":"eA==","private_metadata":"private"});
        if partial {
            value["partial_image_index"] = json!(0);
        }
        format!("event: image_generation.{kind}\ndata: {value}\n\n").into_bytes()
    }
    #[test]
    fn chunk_boundaries_deliver_previews_without_claiming_a_completed_result() {
        let mut reader = ImageStream::new(
            &ImageParameters {
                stream: Some(true),
                partial_images: Some(1),
                ..Default::default()
            },
            false,
        );
        let mut previews = vec![];
        for byte in frame("partial_image", true) {
            previews.extend(reader.push(&[byte]).unwrap());
        }
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0].index, 0);
        assert!(!String::from_utf8_lossy(&previews[0].payload).contains("private"));
        assert!(reader.finish().is_err());
        let mut complete = ImageStream::new(
            &ImageParameters {
                stream: Some(true),
                ..Default::default()
            },
            false,
        );
        for chunk in frame("completed", false).chunks(17) {
            assert!(complete.push(chunk).unwrap().is_empty());
        }
        let result = complete.finish().unwrap();
        let value: Value = serde_json::from_slice(&result).unwrap();
        assert_eq!(value["data"].as_array().unwrap().len(), 1);
        assert!(!String::from_utf8_lossy(&result).contains("private"));
    }
    #[test]
    fn multiple_image_previews_accept_terminals_staged_by_the_edge() {
        for staged in [true, false] {
            let mut reader = ImageStream::new(
                &ImageParameters {
                    n: Some(2),
                    stream: Some(true),
                    partial_images: Some(1),
                    ..Default::default()
                },
                false,
            );
            let partial = frame("partial_image", true);
            let complete = frame("completed", false);
            let frames = if staged {
                [&partial, &partial, &complete, &complete]
            } else {
                [&partial, &complete, &partial, &complete]
            };
            let mut previews = vec![];
            for bytes in frames {
                for chunk in bytes.chunks(11) {
                    previews.extend(reader.push(chunk).unwrap());
                }
            }
            assert_eq!(previews.len(), 2);
            assert!(previews.iter().all(|preview| preview.index == 0));
            let result: Value = serde_json::from_slice(&reader.finish().unwrap()).unwrap();
            assert_eq!(result["data"].as_array().unwrap().len(), 2);
        }
    }

    #[test]
    fn preview_groups_keep_count_order_and_final_result_bounds() {
        for count in [1, 2] {
            let mut reader = ImageStream::new(
                &ImageParameters {
                    n: Some(count),
                    stream: Some(true),
                    partial_images: Some(1),
                    ..Default::default()
                },
                false,
            );
            for _ in 0..count {
                reader.push(&frame("partial_image", true)).unwrap();
            }
            assert!(reader.push(&frame("partial_image", true)).is_err());
        }
        let partial = |index| {
            let event = json!({"type":"image_generation.partial_image","created_at":1,
                "b64_json":"eA==","partial_image_index":index});
            format!("event: image_generation.partial_image\ndata: {event}\n\n").into_bytes()
        };
        for invalid_first_index in [1, 2] {
            let mut reader = ImageStream::new(
                &ImageParameters {
                    n: Some(2),
                    partial_images: Some(2),
                    ..Default::default()
                },
                false,
            );
            assert!(reader.push(&partial(invalid_first_index)).is_err());
        }
        let mut reader = ImageStream::new(
            &ImageParameters {
                n: Some(2),
                partial_images: Some(2),
                ..Default::default()
            },
            false,
        );
        reader.push(&partial(0)).unwrap();
        reader.push(&partial(1)).unwrap();
        assert!(reader.push(&partial(1)).is_err());
        let mut missing = ImageStream::new(
            &ImageParameters {
                n: Some(2),
                partial_images: Some(1),
                ..Default::default()
            },
            false,
        );
        missing.push(&partial(0)).unwrap();
        missing.push(&partial(0)).unwrap();
        missing.push(&frame("completed", false)).unwrap();
        assert!(
            missing.finish().is_err(),
            "previews do not complete a missing result"
        );
    }

    #[test]
    fn mismatched_or_duplicate_terminals_cannot_become_saved_images() {
        let mut duplicate = ImageStream::new(&ImageParameters::default(), false);
        duplicate.push(&frame("completed", false)).unwrap();
        assert!(duplicate.push(&frame("completed", false)).is_err());
        let mut wrong = ImageStream::new(&ImageParameters::default(), true);
        assert!(wrong.push(&frame("completed", false)).is_err());
        let mut missing = ImageStream::new(
            &ImageParameters {
                n: Some(2),
                ..Default::default()
            },
            false,
        );
        missing.push(&frame("completed", false)).unwrap();
        assert!(missing.finish().is_err());
    }
}
