use clap::ValueEnum;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum AnalysisType {
    Language,
    German,
    Decision,
    Full,
}