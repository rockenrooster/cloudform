//! Pool round-trip. `harness = false`: this binary is both the test and, when started with
//! `worker`, the worker process (like `cloudform.exe worker`).

use std::sync::Arc;
use std::time::Duration;

use cf_media::pool::WorkerPool;
use cf_media::worker::{Request, Response};
use cf_media::{ThumbFormat, ThumbSpec};

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("worker") => return cf_media::worker::serve().unwrap(),
        Some("exit") => return, // a worker that dies at once
        Some("hang") => return std::thread::sleep(Duration::from_secs(600)), // one that never answers
        _ => {}
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.png");
    image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 4, y as u8 * 5, 128]))
        .save(&src)
        .unwrap();
    let exe = std::env::current_exe().unwrap();
    let grid = ThumbSpec {
        max_px: 32,
        format: ThumbFormat::Webp,
        quality: 70,
    };

    tokio::runtime::Runtime::new().unwrap().block_on(async {
        // 2 workers, 8 concurrent calls: queued, not deadlocked.
        let pool = Arc::new(WorkerPool::new(
            exe.clone(),
            vec!["worker".into()],
            2,
            512,
            Duration::from_secs(60),
        ));
        let calls: Vec<_> = (0..8)
            .map(|i| {
                let (pool, path, out) = (
                    pool.clone(),
                    src.clone(),
                    dir.path().join(format!("t{i}.webp")),
                );
                tokio::spawn(async move {
                    (
                        pool.call(Request::Process {
                            path,
                            grid,
                            out: out.clone(),
                        })
                        .await,
                        out,
                    )
                })
            })
            .collect();
        for call in calls {
            match call.await.unwrap() {
                (Ok(Response::Processed { meta, thumbhash }), out) => {
                    assert_eq!((meta.width, meta.height), (64, 48));
                    assert!(thumbhash.is_some_and(|h| !h.is_empty()));
                    assert_eq!(image::image_dimensions(&out).unwrap(), (32, 24));
                }
                other => panic!("unexpected: {other:?}"),
            }
        }
        let out = dir.path().join("p.jpg");
        let spec = ThumbSpec {
            max_px: 16,
            format: ThumbFormat::Jpeg,
            quality: 80,
        };
        assert!(matches!(
            pool.call(Request::Render {
                path: src.clone(),
                spec,
                out
            })
            .await,
            Ok(Response::Rendered)
        ));
        match pool
            .call(Request::Probe { path: src.clone() })
            .await
            .unwrap()
        {
            Response::Probed { meta } => assert_eq!(meta.mime, "image/png"),
            other => panic!("unexpected: {other:?}"),
        }
        let missing = pool
            .call(Request::Probe {
                path: dir.path().join("missing.jpg"),
            })
            .await
            .unwrap();
        assert!(matches!(missing, Response::Error { .. }), "{missing:?}");

        // The caller goes away mid-way (someone swiped on): its picture is finished all the same.
        let one = WorkerPool::new(
            exe.clone(),
            vec!["worker".into()],
            1,
            512,
            Duration::from_secs(60),
        );
        let left = dir.path().join("left.webp");
        let req = Request::Process {
            path: src.clone(),
            grid,
            out: left.clone(),
        };
        // Starting the worker alone takes longer than this.
        let gone = tokio::time::timeout(Duration::from_millis(2), one.call(req)).await;
        assert!(gone.is_err(), "answered before the caller could leave");
        for _ in 0..200 {
            if left.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(left.exists(), "given up with its caller");

        // A worker that misses its deadline is killed and the call fails.
        let slow = WorkerPool::new(
            exe.clone(),
            vec!["hang".into()],
            1,
            512,
            Duration::from_millis(300),
        );
        let started = std::time::Instant::now();
        assert!(
            slow.call(Request::Probe { path: src.clone() })
                .await
                .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(10));

        // A worker that dies is an error, not a hang.
        let broken = WorkerPool::new(
            exe.clone(),
            vec!["exit".into()],
            1,
            512,
            Duration::from_secs(60),
        );
        assert!(
            broken
                .call(Request::Probe { path: src.clone() })
                .await
                .is_err()
        );

        // The Job Object memory limit stops a decode that needs more (3000² RGB = 27 MB).
        #[cfg(windows)]
        {
            let big = dir.path().join("big.png");
            image::RgbImage::new(3000, 3000).save(&big).unwrap();
            let tight = WorkerPool::new(exe, vec!["worker".into()], 1, 16, Duration::from_secs(60));
            let out = dir.path().join("big.webp");
            assert!(
                tight
                    .call(Request::Process {
                        path: big.clone(),
                        grid,
                        out: out.clone()
                    })
                    .await
                    .is_err()
            );
            assert!(matches!(
                pool.call(Request::Process {
                    path: big,
                    grid,
                    out
                })
                .await,
                Ok(Response::Processed { .. })
            ));
        }
    });
    println!("pool: ok");
}
