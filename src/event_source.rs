use std::{collections::VecDeque, time::SystemTime};

use humantime::{Rfc3339Timestamp, format_rfc3339, parse_rfc3339_weak};
use rtlola_interpreter::time::AbsoluteRfc;
use rtlola_interpreter_macros::ValueFactory;
use rtlola_io_plugins::inputs::EventSource;
use serde::{Serialize, Deserialize};
use serde_json::json;

#[derive(ValueFactory, Serialize, Deserialize, Debug, Clone)]
pub struct DSARecord {
    id: u64,
    created_at: String,
    content_language: Option<String>,
    automated_decision: Option<String>
}

#[derive(Debug)]
pub enum DSAError {
    Call(reqwest::Error),
    Conversion(reqwest::Error),
    TimeConversion(humantime::TimestampError),
}

impl std::fmt::Display for DSAError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DSAError::Call(err) => write!(f, "Call error: {}", err),
            DSAError::Conversion(err) => write!(f, "Conversion error: {:?}", err),
            DSAError::TimeConversion(err) => write!(f, "Time conversion error: {}", err),
        }
    }
}

impl std::error::Error for DSAError {}

#[derive(Deserialize, Debug)]
struct DSAHit {
    _source: DSARecord,
}

#[derive(Deserialize, Debug)]
struct DSAHits {
    //max_score: f64,
    hits: Vec<DSAHit>,
}
#[derive(Deserialize, Debug)]
struct DSAResponse {
    took: usize,
    timed_out: bool,
    num_reduce_phases: usize,
    hits: DSAHits,
}

const URL: &'static str = "https://transparency.dsa.ec.europa.eu/api/v1/research/search";
impl DSAEventSource {
    fn new_call(&mut self) -> Result<(), DSAError> {
        // Converts time to rfc format
        let from_str = format_rfc3339(self.from).to_string();
        let to_str = format_rfc3339(self.to).to_string();

        // Building the must clause for the API request
        let must_clause = match self.analysis.as_str() {
            "language" => json!([{ "exists": { "field": "content_language" } }]),
            "decision" => json!([{ "exists": { "field": "automated_decision" } }]),
            _ => json!([
                { "exists": { "field": "content_language" } },
                { "exists": { "field": "automated_decision" } }
            ]),
        };

        // API request
        let request = json!({
            "from": self.page_id,
            "size": self.pagesize,
            "query": {
                "bool": {
                    "must": must_clause,
                    "filter": [
                        {
                            "range": {
                                "created_at": {
                                    "gte": from_str,
                                    "lte": to_str,
                                }
                            }
                        }
                    ]
                }
            },
            "sort": [
                { "created_at": "asc" },
                { "_id": "asc" }
            ]
        });

        // Page counter
        self.page_id += 1;

        // Perform the query
        let respone = reqwest::blocking::Client::new()
            .post(URL)
            .bearer_auth(self.key.clone())
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&request)
            .send()
            .map_err(|e| DSAError::Call(e))?;
        //dbg!(respone.text());
        let data: DSAResponse = respone.json().map_err(|e| DSAError::Conversion(e))?;

        // Convert hits and store in buffer
        let new_buffer = data
            .hits
            .hits
            .into_iter()
            .map(|r| r._source)
            .map(|r| {
                parse_rfc3339_weak(&r.created_at)
                    .map_err(|e| DSAError::TimeConversion(e))
                    .map(|ts| {
                        let record = self.make_record(r);
                        (format_rfc3339(ts), record)
                    })
            })
            .collect::<Result<_, _>>()?;
        self.buffer = dbg!(new_buffer);
        // current_ts: format_rfc3339(from),
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct DSAEventSource {
    from: SystemTime,
    to: SystemTime,
    key: String,
    page_id: usize,
    pagesize: usize,
    analysis: String,
    buffer: VecDeque<(Rfc3339Timestamp, DSARecord)>,
}

impl DSAEventSource {
    pub fn new(from: SystemTime, to: SystemTime, key: String, pagesize: usize, analysis: String) -> Self {
        DSAEventSource {
            from,
            to,
            key,
            page_id: 0,
            pagesize,
            analysis,
            buffer: VecDeque::new(),
        }
    }
}

impl DSAEventSource {
    fn make_record(&self, src: DSARecord) -> DSARecord {
        let DSARecord {
            id,
            created_at,
            content_language,
            automated_decision,
        } = src;

        match self.analysis.as_str() {
            "language" => DSARecord {
                id,
                created_at,
                content_language,
                automated_decision: None,
            },
            "decision" => DSARecord {
                id,
                created_at,
                content_language: None,
                automated_decision,
            },
            _ => DSARecord {
                id,
                created_at,
                content_language,
                automated_decision,
            },
        }
    }
}


impl EventSource<AbsoluteRfc> for DSAEventSource {
    type Record = DSARecord;

    type Error = DSAError;

    fn init_data(
        &self,
    ) -> Result<
        <<Self::Record as rtlola_interpreter::input::AssociatedEventFactory>::Factory as rtlola_interpreter::input::EventFactory>::CreationData,
        Self::Error,
    >{
        Ok(())
    }

    fn next_event(
        &mut self,
    ) -> Result<
        Option<(
            Self::Record,
            <AbsoluteRfc as rtlola_interpreter::time::TimeRepresentation>::InnerTime,
        )>,
        Self::Error,
    > {
        // Check if there are still values in the buffer
        if let Some((ts, r)) = self.buffer.pop_front() {
            Ok(Some((r, ts)))
        } else {
            // make new api call and update buffer
            self.new_call()?;
            if let Some((ts, r)) = self.buffer.pop_front() {
                Ok(Some((r, ts)))
            } else {
                Ok(None)
            }
        }
    }
}
