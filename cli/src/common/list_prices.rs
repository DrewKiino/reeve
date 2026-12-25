pub struct ListPrice {
    pub model: &'static str,
    pub input_usd_per_million: f64,
    pub cache_write_5m_usd_per_million: f64,
    pub cache_write_1h_usd_per_million: f64,
    pub cache_read_usd_per_million: f64,
    pub output_usd_per_million: f64,
}

pub const LIST_PRICES_THAT_REPRODUCE_THE_HARNESS_COSTS: [ListPrice; 2] = [
    ListPrice {
        model: "claude-opus-5-5",
        input_usd_per_million: 4.0,
        cache_write_5m_usd_per_million: 5.0,
        cache_write_1h_usd_per_million: 8.0,
        cache_read_usd_per_million: 0.2,
        output_usd_per_million: 20.0,
    },
    ListPrice {
        model: "claude-sonnet-5-5",
        input_usd_per_million: 2.0,
        cache_write_5m_usd_per_million: 2.5,
        cache_write_1h_usd_per_million: 4.0,
        cache_read_usd_per_million: 0.1,
        output_usd_per_million: 10.0,
    },
];

pub const COST_OF_A_REQUEST_AT_LIST_PRICES: &str = "(request.input_tokens * list_price.input
      + request.cache_write_5m_tokens * list_price.cache_write_5m
      + request.cache_write_1h_tokens * list_price.cache_write_1h
      + request.cache_read_tokens * list_price.cache_read
      + request.output_tokens * list_price.output) / 1000000.0";

pub fn list_price_as_a_query_table() -> String {
    let rows: Vec<String> = LIST_PRICES_THAT_REPRODUCE_THE_HARNESS_COSTS
        .iter()
        .map(|price| {
            format!(
                "('{}', {}, {}, {}, {}, {})",
                price.model,
                price.input_usd_per_million,
                price.cache_write_5m_usd_per_million,
                price.cache_write_1h_usd_per_million,
                price.cache_read_usd_per_million,
                price.output_usd_per_million
            )
        })
        .collect();
    format!(
        "list_price(model, input, cache_write_5m, cache_write_1h, cache_read, output) AS (VALUES {})",
        rows.join(", ")
    )
}
