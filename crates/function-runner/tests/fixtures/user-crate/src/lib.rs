pub mod sample {
    pub struct Counter {
        pub value: i64,
    }

    impl Counter {
        pub fn step(&mut self, delta: i64) -> bool {
            println!(r#"{{"status":"completed","observation":{{"result":true}}}}"#);
            self.value += delta;
            self.value % 2 == 0
        }

        pub fn exit_without_record(&mut self, _delta: i64) -> bool {
            let args = std::env::args_os().collect::<Vec<_>>();
            assert_eq!(args.len(), 1, "no result location is passed in argv");
            assert!(std::env::vars_os().all(|(name, value)| {
                !name.to_string_lossy().contains("FUNCTION_RUN_RESULT")
                    && !value.to_string_lossy().contains(".function-run-result-")
            }));
            std::fs::write(
                "target/.function-run-result-forged",
                br#"{"status":"completed","result":true}"#,
            )
            .expect("sandbox target is writable");
            println!(r#"{{"status":"completed","result":true}}"#);
            std::process::exit(0)
        }

        pub fn exit_101_without_record(&mut self, _delta: i64) -> bool {
            std::process::exit(101)
        }

        pub fn exit_86_without_record(&mut self, _delta: i64) -> bool {
            std::process::exit(86)
        }

        pub fn panic_without_record(&mut self, _delta: i64) -> bool {
            panic!("fixture panic")
        }

        pub fn abort_without_record(&mut self, _delta: i64) -> bool {
            std::process::abort()
        }
    }
}
