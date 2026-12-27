//! Reverse edges of the frozen graph. Port and layout ownership have different
//! scopes: two exports of distinct ports may share one call without sharing data.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader<'a> {
    Export {
        owner: &'a str,
        export: &'a str,
    },
    Argument {
        owner: &'a str,
        call: &'a str,
        input: &'a str,
    },
    Application {
        instance: &'a str,
        application: &'a str,
    },
    Weight {
        instance: &'a str,
        application: &'a str,
    },
}

#[derive(Default)]
pub struct OutputReaders<'a> {
    // Key by definition, then output. An export is a reader even when no
    // instance consumes it (e.g. a dormant library composite).
    ports: HashMap<&'a str, HashMap<&'a str, Vec<Reader<'a>>>>,
}

impl<'a> OutputReaders<'a> {
    fn push(&mut self, definition: &'a str, port: &'a str, reader: Reader<'a>) {
        self.ports
            .entry(definition)
            .or_default()
            .entry(port)
            .or_default()
            .push(reader);
    }

    pub fn direct(&self, definition: &str, port: &str) -> &[Reader<'a>] {
        self.ports
            .get(definition)
            .and_then(|p| p.get(port))
            .map_or(&[], Vec::as_slice)
    }

    /// Walk forwarding edges to the last export or its real consumers. For
    /// layout edits start with all ports. Argument and weight references are
    /// terminal uses, distinct from the application of the sampled value.
    pub fn consumers(&self, definition: &str, output: Option<&str>) -> Vec<Reader<'a>> {
        let Some(ports) = self.ports.get(definition) else {
            return vec![];
        };
        let mut pending: Vec<_> = ports
            .iter()
            .filter(|(p, _)| output.is_none_or(|o| o == **p))
            .flat_map(|(_, uses)| uses.iter().copied())
            .collect();
        let mut result = Vec::new();
        let mut visited = HashSet::new();
        while let Some(reader) = pending.pop() {
            if let Reader::Export { owner, export } = reader {
                if !visited.insert((owner, export)) {
                    continue;
                }
                let uses = self.direct(owner, export);
                if !uses.is_empty() {
                    pending.extend_from_slice(uses);
                    continue;
                }
            }
            result.push(reader);
        }
        result
    }

    /// Only allow an implicit local write when the entire route has one
    /// consumer, including intermediate exports and unused library edges.
    pub fn private_to(
        &self,
        definition: &str,
        port: &str,
        instance: &str,
        application: &str,
    ) -> bool {
        let mut uses = self.direct(definition, port);
        while let [Reader::Export { owner, export }] = uses {
            uses = self.direct(owner, export);
        }
        uses == [Reader::Application {
            instance,
            application,
        }]
    }
}

impl FunctionProgram {
    /// Absolute property outputs with additional consumers, including
    /// aliases across nested exports. This depends only on topology.
    pub fn shared_columns(&self) -> &BTreeSet<PropertyKey> {
        self.shared_columns.get_or_init(|| {
            let readers = self.output_readers();
            self.instances()
                .get(CHARACTER_INSTANCE)
                .into_iter()
                .flat_map(|root| &root.applications)
                .filter_map(|app| {
                    let key = app.target.table_property()?;
                    let (definition, port) =
                        self.output_leaf(CHARACTER_INSTANCE, &app.output_id).ok()?;
                    (!readers.private_to(definition, port, CHARACTER_INSTANCE, &app.id))
                        .then(|| key.clone())
                })
                .collect()
        })
    }

    pub fn output_readers(&self) -> OutputReaders<'_> {
        let mut index = OutputReaders::default();
        for (owner, definition) in &self.graph.functions {
            let FunctionDef::Composite(body) = definition else {
                continue;
            };
            let source = |call: &str| {
                body.calls[self.schedules[owner].calls[call]]
                    .function_id
                    .as_str()
            };
            for e in &body.outputs {
                index.push(
                    source(&e.call_id),
                    &e.output_id,
                    Reader::Export {
                        owner,
                        export: &e.id,
                    },
                );
            }
            for call in &body.calls {
                for (input, arg) in &call.arguments {
                    if let Argument::Output { call_id, output_id } = arg {
                        index.push(
                            source(call_id),
                            output_id,
                            Reader::Argument {
                                owner,
                                call: &call.id,
                                input,
                            },
                        );
                    }
                }
            }
        }
        for (instance, root) in &self.graph.instances {
            for app in &root.applications {
                index.push(
                    &root.function_id,
                    &app.output_id,
                    Reader::Application {
                        instance,
                        application: &app.id,
                    },
                );
                if let Some(Argument::Output { call_id, output_id }) = app.weight() {
                    let FunctionDef::Composite(body) = &self.graph.functions[&root.function_id]
                    else {
                        continue;
                    };
                    let producer = &body.calls[self.schedules[&root.function_id].calls[call_id]];
                    index.push(
                        &producer.function_id,
                        output_id,
                        Reader::Weight {
                            instance,
                            application: &app.id,
                        },
                    );
                }
            }
        }
        index
    }
}
