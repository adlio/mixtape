//! The request format that each AWS service expects.
//!
//! AWS services don't share one format. A service rejects a JSON request with the
//! wrong content type version, and some take form parameters instead of JSON.

use serde_json::Value;
use std::collections::HashMap;
use url::form_urlencoded;

const JSON_1_0: &str = "application/x-amz-json-1.0";
const JSON_1_1: &str = "application/x-amz-json-1.1";
const FORM: &str = "application/x-www-form-urlencoded; charset=utf-8";

/// Services with a JSON protocol, and the prefix of their `x-amz-target` header.
const JSON_SERVICES: &[(&str, &str, &str)] = &[
    (
        "application-autoscaling",
        JSON_1_1,
        "AnyScaleFrontendService",
    ),
    ("athena", JSON_1_1, "AmazonAthena"),
    ("cloudwatch", JSON_1_0, "GraniteServiceVersion20100801"),
    ("codebuild", JSON_1_1, "CodeBuild_20161006"),
    ("codecommit", JSON_1_1, "CodeCommit_20150413"),
    ("codedeploy", JSON_1_1, "CodeDeploy_20141006"),
    ("codepipeline", JSON_1_1, "CodePipeline_20150709"),
    ("cognito-identity", JSON_1_1, "AWSCognitoIdentityService"),
    ("cognito-idp", JSON_1_1, "AWSCognitoIdentityProviderService"),
    ("comprehend", JSON_1_1, "Comprehend_20171127"),
    ("dynamodb", JSON_1_0, "DynamoDB_20120810"),
    ("ecr", JSON_1_1, "AmazonEC2ContainerRegistry_V20150921"),
    ("ecs", JSON_1_1, "AmazonEC2ContainerServiceV20141113"),
    ("elasticache", JSON_1_1, "AmazonElastiCacheV9"),
    ("events", JSON_1_1, "AWSEvents"),
    ("glue", JSON_1_1, "AWSGlue"),
    ("kinesis", JSON_1_1, "Kinesis_20131202"),
    ("kms", JSON_1_1, "TrentService"),
    ("logs", JSON_1_1, "Logs_20140328"),
    ("monitoring", JSON_1_0, "GraniteServiceVersion20100801"),
    ("redshift-data", JSON_1_1, "RedshiftData"),
    ("rekognition", JSON_1_1, "RekognitionService"),
    ("sagemaker", JSON_1_1, "SageMaker"),
    ("secretsmanager", JSON_1_1, "secretsmanager"),
    ("sqs", JSON_1_0, "AmazonSQS"),
    ("ssm", JSON_1_1, "AmazonSSM"),
    ("states", JSON_1_0, "AWSStepFunctions"),
    ("stepfunctions", JSON_1_0, "AWSStepFunctions"),
    ("textract", JSON_1_1, "Textract"),
    ("transcribe", JSON_1_1, "Transcribe"),
    ("translate", JSON_1_1, "AWSShineFrontendService_20170701"),
];

/// Services with the Query protocol, and their API version.
const QUERY_SERVICES: &[(&str, &str)] = &[
    ("cloudformation", "2010-05-15"),
    ("iam", "2010-05-08"),
    ("sns", "2010-03-31"),
    ("sts", "2011-06-15"),
];

pub(super) fn supported_services() -> Vec<&'static str> {
    let mut names: Vec<&str> = JSON_SERVICES.iter().map(|(name, ..)| *name).collect();
    names.extend(QUERY_SERVICES.iter().map(|(name, _)| *name));
    names.sort_unstable();
    names
}

/// Where a request goes, and the service and region that its signature names.
#[derive(Debug, PartialEq)]
pub(super) struct Endpoint<'a> {
    pub url: String,
    pub signing_name: &'a str,
    pub signing_region: &'a str,
}

pub(super) fn endpoint<'a>(service: &'a str, region: &'a str) -> Endpoint<'a> {
    // Some services have a host name that differs from their usual name.
    let host = match service {
        "cloudwatch" => "monitoring",
        "stepfunctions" => "states",
        other => other,
    };
    let (url, signing_region) = match service {
        // IAM has one endpoint, which accepts only signatures for us-east-1.
        "iam" => ("https://iam.amazonaws.com".to_string(), "us-east-1"),
        "sts" if region == "us-east-1" => ("https://sts.amazonaws.com".to_string(), region),
        _ => (format!("https://{host}.{region}.amazonaws.com"), region),
    };
    Endpoint {
        url,
        signing_name: host,
        signing_region,
    }
}

/// The parts of a request that depend on the protocol.
#[derive(Debug, PartialEq)]
pub(super) struct Payload {
    pub content_type: &'static str,
    pub target: Option<String>,
    pub body: String,
}

/// Build the payload, or explain why the tool can't call this service.
pub(super) fn payload(
    service: &str,
    operation: &str,
    parameters: &Value,
    custom_targets: &HashMap<String, String>,
) -> Result<Payload, String> {
    let custom = custom_targets.get(service).map(String::as_str);
    let known = JSON_SERVICES.iter().find(|(name, ..)| *name == service);

    // A target from the application makes any service a JSON one.
    if let Some(prefix) = custom.or(known.map(|(_, _, prefix)| *prefix)) {
        return Ok(Payload {
            content_type: known.map_or(JSON_1_1, |(_, content_type, _)| *content_type),
            target: Some(format!("{prefix}.{operation}")),
            body: parameters.to_string(),
        });
    }

    if let Some((_, version)) = QUERY_SERVICES.iter().find(|(name, _)| *name == service) {
        let mut form = form_urlencoded::Serializer::new(String::new());
        form.append_pair("Action", operation);
        form.append_pair("Version", version);
        if let Value::Object(fields) = parameters {
            for (name, value) in fields {
                append_query(&mut form, name, name, value);
            }
        }
        return Ok(Payload {
            content_type: FORM,
            target: None,
            body: form.finish(),
        });
    }

    Err(format!(
        "This tool can't call the AWS service '{service}'. Services with REST APIs, such as s3 and lambda, \
         and ec2 are not supported. Supported services: {}",
        supported_services().join(", ")
    ))
}

/// Add a parameter in the form that the Query protocol uses for nested values, such as
/// `Tags.member.1.Key` for a list and `Attributes.entry.1.key` for a map.
fn append_query(
    form: &mut form_urlencoded::Serializer<'_, String>,
    path: &str,
    name: &str,
    value: &Value,
) {
    match value {
        Value::Null => {}
        Value::Bool(value) => {
            form.append_pair(path, if *value { "true" } else { "false" });
        }
        Value::Number(value) => {
            form.append_pair(path, &value.to_string());
        }
        Value::String(value) => {
            form.append_pair(path, value);
        }
        Value::Array(items) if items.is_empty() => {
            form.append_pair(path, "");
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                append_query(form, &format!("{path}.member.{}", i + 1), "", item);
            }
        }
        // JSON doesn't tell a map from a structure. SNS has the only maps among the
        // Query services, under these two names.
        Value::Object(fields) if matches!(name, "Attributes" | "MessageAttributes") => {
            let (key_name, value_name) = if name == "Attributes" {
                ("key", "value")
            } else {
                ("Name", "Value")
            };
            for (i, (key, value)) in fields.iter().enumerate() {
                let entry = format!("{path}.entry.{}", i + 1);
                form.append_pair(&format!("{entry}.{key_name}"), key);
                append_query(form, &format!("{entry}.{value_name}"), "", value);
            }
        }
        Value::Object(fields) => {
            for (field, value) in fields {
                append_query(form, &format!("{path}.{field}"), field, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build(service: &str, operation: &str, parameters: Value) -> Payload {
        payload(service, operation, &parameters, &HashMap::new()).unwrap()
    }

    fn pairs(payload: &Payload) -> Vec<(String, String)> {
        form_urlencoded::parse(payload.body.as_bytes())
            .into_owned()
            .collect()
    }

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.into(), value.into())
    }

    #[test]
    fn json_services_get_their_own_content_type() {
        // AWS answers 404 when DynamoDB gets 1.1 or CloudWatch Logs gets 1.0.
        let dynamodb = build("dynamodb", "ListTables", json!({"Limit": 1}));
        assert_eq!(dynamodb.content_type, JSON_1_0);
        assert_eq!(
            dynamodb.target.as_deref(),
            Some("DynamoDB_20120810.ListTables")
        );
        assert_eq!(dynamodb.body, r#"{"Limit":1}"#);

        for service in ["cloudwatch", "monitoring", "sqs", "states", "stepfunctions"] {
            assert_eq!(build(service, "List", json!({})).content_type, JSON_1_0);
        }
        for service in ["ecs", "logs", "secretsmanager", "ssm"] {
            assert_eq!(build(service, "List", json!({})).content_type, JSON_1_1);
        }
    }

    #[test]
    fn query_services_get_form_parameters() {
        let sts = build("sts", "GetCallerIdentity", json!({}));
        assert_eq!(sts.content_type, FORM);
        assert_eq!(sts.target, None);
        assert_eq!(sts.body, "Action=GetCallerIdentity&Version=2011-06-15");
    }

    #[test]
    fn query_parameters_flatten_lists_and_structures() {
        let payload = build(
            "iam",
            "CreateRole",
            json!({
                "Description": "a&b=c",
                "Empty": [],
                "MaxSessionDuration": 3600,
                "Nothing": null,
                "Tags": [{"Key": "team", "Value": "x"}, {"Key": "env", "Value": "y"}],
                "Verbose": true,
            }),
        );
        let mut pairs = pairs(&payload);
        pairs.sort();
        assert_eq!(
            pairs,
            [
                pair("Action", "CreateRole"),
                pair("Description", "a&b=c"),
                pair("Empty", ""),
                pair("MaxSessionDuration", "3600"),
                pair("Tags.member.1.Key", "team"),
                pair("Tags.member.1.Value", "x"),
                pair("Tags.member.2.Key", "env"),
                pair("Tags.member.2.Value", "y"),
                pair("Verbose", "true"),
                pair("Version", "2010-05-08"),
            ]
        );
    }

    #[test]
    fn query_parameters_number_map_entries() {
        let topic = build(
            "sns",
            "CreateTopic",
            json!({"Attributes": {"DisplayName": "Alerts"}}),
        );
        assert!(pairs(&topic).contains(&pair("Attributes.entry.1.key", "DisplayName")));
        assert!(pairs(&topic).contains(&pair("Attributes.entry.1.value", "Alerts")));

        // The same map inside a list
        let batch = build(
            "sns",
            "PublishBatch",
            json!({"PublishBatchRequestEntries": [{
                "MessageAttributes": {"kind": {"DataType": "String", "StringValue": "x"}}
            }]}),
        );
        let prefix = "PublishBatchRequestEntries.member.1.MessageAttributes.entry.1";
        assert!(pairs(&batch).contains(&pair(&format!("{prefix}.Name"), "kind")));
        assert!(pairs(&batch).contains(&pair(&format!("{prefix}.Value.DataType"), "String")));
    }

    #[test]
    fn unsupported_services_are_refused_with_the_alternatives() {
        for service in ["s3", "lambda", "ec2", "bedrock-runtime", "no-such-service"] {
            let error = payload(service, "List", &json!({}), &HashMap::new()).unwrap_err();
            assert!(error.contains(service), "{error}");
            assert!(error.contains("dynamodb"), "{error}");
        }
    }

    #[test]
    fn custom_targets_add_and_override_services() {
        let custom = HashMap::from([
            ("acm".to_string(), "CertificateManager".to_string()),
            ("dynamodb".to_string(), "DynamoDB_20990101".to_string()),
        ]);
        let acm = payload("acm", "ListCertificates", &json!({}), &custom).unwrap();
        assert_eq!(acm.content_type, JSON_1_1);
        assert_eq!(
            acm.target.as_deref(),
            Some("CertificateManager.ListCertificates")
        );

        let dynamodb = payload("dynamodb", "Scan", &json!({}), &custom).unwrap();
        assert_eq!(dynamodb.content_type, JSON_1_0);
        assert_eq!(dynamodb.target.as_deref(), Some("DynamoDB_20990101.Scan"));
    }

    #[test]
    fn endpoints_use_the_real_host_and_signing_scope() {
        let check = |service, region, url: &str, signing_name, signing_region| {
            assert_eq!(
                endpoint(service, region),
                Endpoint {
                    url: url.into(),
                    signing_name,
                    signing_region
                }
            );
        };
        check(
            "dynamodb",
            "eu-west-1",
            "https://dynamodb.eu-west-1.amazonaws.com",
            "dynamodb",
            "eu-west-1",
        );
        check(
            "stepfunctions",
            "us-west-2",
            "https://states.us-west-2.amazonaws.com",
            "states",
            "us-west-2",
        );
        check(
            "cloudwatch",
            "us-west-2",
            "https://monitoring.us-west-2.amazonaws.com",
            "monitoring",
            "us-west-2",
        );
        check(
            "iam",
            "eu-west-1",
            "https://iam.amazonaws.com",
            "iam",
            "us-east-1",
        );
        check(
            "sts",
            "us-east-1",
            "https://sts.amazonaws.com",
            "sts",
            "us-east-1",
        );
        check(
            "sts",
            "us-west-2",
            "https://sts.us-west-2.amazonaws.com",
            "sts",
            "us-west-2",
        );
    }
}
