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

        pub fn step_result(&mut self, delta: i64) -> Result<i64, i8> {
            self.value += delta;
            if delta > 0 {
                Err(1)
            } else {
                Ok(self.value)
            }
        }

        pub fn exit_without_record(&mut self, _delta: i64) -> bool {
            let args = std::env::args_os().collect::<Vec<_>>();
            assert_eq!(args.len(), 2, "only the child selector is passed in argv");
            assert_eq!(args[1], "--filament-function-run-child");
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

        pub fn exit_134_without_record(&mut self, _delta: i64) -> bool {
            std::process::exit(134)
        }

        pub fn panic_without_record(&mut self, _delta: i64) -> bool {
            panic!("fixture panic")
        }

        pub fn abort_without_record(&mut self, _delta: i64) -> bool {
            std::process::abort()
        }

        pub fn overflow_stack(&mut self, _delta: i64) -> bool {
            std::thread::Builder::new()
                .stack_size(64 * 1024)
                .spawn(|| stack_frames(std::hint::black_box(1024)))
                .expect("start stack overflow worker")
                .join()
                .expect("join stack overflow worker")
                != 0
        }
    }

    #[inline(never)]
    fn stack_frames(depth: usize) -> usize {
        let frame = std::hint::black_box([0_u8; 4096]);
        if depth == 0 {
            return usize::from(frame[0]);
        }
        let child = stack_frames(depth - 1);
        child + usize::from(std::hint::black_box(frame[depth % frame.len()]))
    }
}
