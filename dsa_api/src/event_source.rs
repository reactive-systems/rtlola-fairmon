use std::{collections::VecDeque, time::SystemTime};

use crate::analysis::AnalysisType;
use humantime::{Rfc3339Timestamp, format_rfc3339, parse_rfc3339_weak};
use rtlola_interpreter_macros::ValueFactory;
use rtlola_io_plugins::{
    inputs::{AssociatedEventFactory, EventFactory, EventSource},
    time::{AbsoluteRfc, TimeRepresentation},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::UNIX_EPOCH;

#[derive(ValueFactory, Serialize, Deserialize, Debug, Clone)]
pub struct DSARecord {
    id: u64,
    created_at: String,
    content_language: Option<String>,
    automated_decision: String,
    automated_detection: bool,
    platform_name: String,
    application_date: String,
}

#[derive(ValueFactory, Serialize, Deserialize, Debug, Clone)]
pub struct DSARecordConverted {
    id: u64,
    created_at: String,
    created_at_unix: u64,
    application_date: String,
    application_date_unix: u64,
    content_language: Option<String>,
    automated_decision: String,
    automated_detection: bool,
    platform_name: String,
}

fn to_unix(ts: &str) -> Result<u64, DSAError> {
    let system_time: SystemTime = parse_rfc3339_weak(ts).map_err(DSAError::TimeConversion)?;

    let dur = system_time.duration_since(UNIX_EPOCH).unwrap_or_default();

    Ok(dur.as_secs())
}

impl DSARecord {
    pub fn into_converted(self) -> Result<DSARecordConverted, DSAError> {
        let DSARecord {
            id,
            created_at,
            content_language,
            automated_decision,
            automated_detection,
            platform_name,
            application_date,
        } = self;

        Ok(DSARecordConverted {
            id,
            created_at_unix: to_unix(&created_at)?,
            created_at,
            application_date_unix: to_unix(&application_date)?,
            application_date,
            content_language: content_language,
            automated_decision,
            automated_detection,
            platform_name: platform_name,
        })
    }
}

#[derive(Debug)]
pub enum DSAError {
    Call(reqwest::Error),
    Conversion(reqwest::Error),
    TimeConversion(humantime::TimestampError),
    TooManyAttempts,
    Message(String),
}

impl std::fmt::Display for DSAError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DSAError::Call(err) => write!(f, "Call error: {}", err),
            DSAError::Conversion(err) => write!(f, "Conversion error: {:?}", err),
            DSAError::TimeConversion(err) => write!(f, "Time conversion error: {}", err),
            DSAError::Message(err) => write!(f, "API message: {}", err),
            DSAError::TooManyAttempts => write!(f, "API message: too many attempts"),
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
#[serde(untagged)]
enum DSAResponse {
    Data { hits: DSAHits },
    Message { message: String },
    Other(Value),
}

const URL: &'static str = "https://transparency.dsa.ec.europa.eu/api/v1/research/search";
impl DSAEventSource {
    fn build_must_clause(&self) -> serde_json::Value {
        AnalysisType::build_combined_clause(&self.analysis)
    }

    fn new_call(&mut self) -> Result<(), DSAError> {
        // Converts time to rfc format
        let from_str = format_rfc3339(self.from).to_string();
        let to_str = format_rfc3339(self.to).to_string();
        let must_clause = self.build_must_clause();

        // API request
        let request = json!({
            "from": 0,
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
                        },
                        {
                            "range": {
                                "id": {
                                    "gte": self.current_id,
                                }
                            }
                        }
                    ]
                }
            },
            "sort": [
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
        // let text = respone.text().expect("convert to text");
        // let Ok(data): Result<_, _> = serde_json::from_str::<DSAResponse>(&text) else {
        //     panic!("{}", text);
        // };
        let data: DSAResponse = respone.json().map_err(|e| DSAError::Conversion(e))?;
        let hits = match data {
            DSAResponse::Data { hits, .. } => hits,
            DSAResponse::Message { message }
                if message.trim().to_lowercase() == "too many attempts." =>
            {
                return Err(DSAError::TooManyAttempts);
            }
            DSAResponse::Message { message } => return Err(DSAError::Message(message)),
            DSAResponse::Other(value) => panic!("{value:#?}"),
        };

        // Convert hits and store in buffer
        let new_buffer = hits
            .hits
            .into_iter()
            .map(|r| r._source)
            .map(|r| {
                let ts = parse_rfc3339_weak(&r.created_at).map_err(DSAError::TimeConversion)?;

                let converted = r.into_converted()?;

                Ok((format_rfc3339(ts), converted))
            })
            .collect::<Result<_, _>>()?;

        self.buffer = new_buffer;
        if let Some((_, record)) = self.buffer.back() {
            self.current_id = record.id + 1;
        }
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
    analysis: Vec<AnalysisType>,
    buffer: VecDeque<(Rfc3339Timestamp, DSARecordConverted)>,
    current_id: u64,
}

impl DSAEventSource {
    pub fn new(
        from: SystemTime,
        to: SystemTime,
        key: String,
        pagesize: usize,
        analysis: Vec<AnalysisType>,
    ) -> Self {
        DSAEventSource {
            from,
            to,
            key,
            page_id: 0,
            pagesize,
            analysis,
            buffer: VecDeque::new(),
            current_id: 0,
        }
    }
}

impl EventSource<AbsoluteRfc> for DSAEventSource {
    type Record = DSARecordConverted;

    type Error = DSAError;

    fn init_data(
        &self,
    ) -> Result<
        <<Self::Record as AssociatedEventFactory>::Factory as EventFactory>::CreationData,
        Self::Error,
    > {
        Ok(())
    }

    fn next_event(
        &mut self,
    ) -> Result<Option<(Self::Record, <AbsoluteRfc as TimeRepresentation>::InnerTime)>, Self::Error>
    {
        // Check if there are still values in the buffer
        if let Some((ts, r)) = self.buffer.pop_front() {
            Ok(Some((r, ts.into())))
        } else {
            // make new api call and update buffer
            self.new_call()?;
            if let Some((ts, r)) = self.buffer.pop_front() {
                Ok(Some((r, ts.into())))
            } else {
                Ok(None)
            }
        }
    }
}
