use std::sync::Arc;
use std::sync::Mutex;

use aer_execution::ExecutionId;

use crate::LocalProcessManager;
use crate::LocalProcessRuntimeConfig;
use crate::LocalProcessRuntimeError;
use crate::ManagedProcessEventPayload;
use crate::ManagedProcessMode;
use crate::ManagedProcessOptions;
use crate::ManagedProcessStatus;
use crate::TerminalSize;
use crate::tests::test_support::command;
use crate::tests::test_support::wait_until;

#[test]
fn manager_spawns_and_lists_managed_process() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
    let snapshot = manager.spawn_managed(
        &command(&["/bin/echo", "hello"])?,
        ExecutionId("exec-test".to_string()),
    )?;

    assert_eq!(snapshot.status, ManagedProcessStatus::Running);
    assert_eq!(manager.list()?.len(), 1);

    wait_until(|| {
        let exited = manager
            .get(&snapshot.id)
            .is_ok_and(|snapshot| snapshot.status == ManagedProcessStatus::Exited);
        let output_ready = manager
            .read_output(&snapshot.id)
            .is_ok_and(|output| output.stdout == "hello\n");
        exited && output_ready
    });
    let output = manager.read_output(&snapshot.id)?;
    assert_eq!(output.stdout, "hello\n");
    Ok(())
}

#[test]
fn manager_emits_managed_process_events() -> Result<(), Box<dyn std::error::Error>> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    let manager = LocalProcessManager::new_with_event_sink(
        LocalProcessRuntimeConfig::default(),
        Some(Arc::new(move |event| {
            sink_events.lock().expect("event mutex").push(event);
        })),
    )?;
    let snapshot = manager.spawn_managed(
        &command(&["/bin/echo", "evented"])?,
        ExecutionId("exec-test".to_string()),
    )?;

    wait_until(|| {
        events.lock().expect("event mutex").iter().any(|event| {
            event.process_id == snapshot.id
                && matches!(
                    &event.payload,
                    ManagedProcessEventPayload::OutputDelta { text, .. }
                        if text.contains("evented")
                )
        })
    });
    wait_until(|| {
        events.lock().expect("event mutex").iter().any(|event| {
            event.process_id == snapshot.id
                && matches!(
                    event.payload,
                    ManagedProcessEventPayload::Exited { exit_code: 0 }
                )
        })
    });
    Ok(())
}

#[test]
fn manager_writes_stdin_to_managed_process() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
    let snapshot = manager.spawn_managed(
        &command(&["/bin/cat"])?,
        ExecutionId("exec-test".to_string()),
    )?;

    manager.write_stdin(&snapshot.id, b"hello\n".to_vec())?;
    manager.close_stdin(&snapshot.id)?;

    wait_until(|| {
        manager
            .read_output(&snapshot.id)
            .is_ok_and(|output| output.stdout.contains("hello"))
    });
    wait_until(|| {
        manager
            .get(&snapshot.id)
            .is_ok_and(|snapshot| snapshot.status == ManagedProcessStatus::Exited)
    });
    let output = manager.read_output(&snapshot.id)?;
    assert_eq!(output.stdout, "hello\n");
    Ok(())
}

#[test]
fn manager_terminates_managed_process() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
    let snapshot = manager.spawn_managed(
        &command(&["/bin/sh", "-c", "sleep 5"])?,
        ExecutionId("exec-test".to_string()),
    )?;

    let terminated = manager.terminate(&snapshot.id)?;
    assert_eq!(terminated.status, ManagedProcessStatus::Terminated);
    Ok(())
}

#[test]
fn manager_spawns_pty_process_and_resizes() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
    let snapshot = manager.spawn_managed_with_options(
        &command(&["/bin/sh"])?,
        ExecutionId("exec-test".to_string()),
        ManagedProcessOptions {
            mode: ManagedProcessMode::Pty,
            terminal_size: TerminalSize { rows: 12, cols: 40 },
        },
    )?;

    assert_eq!(snapshot.mode, ManagedProcessMode::Pty);
    manager.resize(&snapshot.id, TerminalSize { rows: 20, cols: 80 })?;
    manager.write_stdin(&snapshot.id, b"printf pty-ok\\n\nexit\n".to_vec())?;

    wait_until(|| {
        manager
            .read_output(&snapshot.id)
            .is_ok_and(|output| output.stdout.contains("pty-ok"))
    });
    let output = manager.read_output(&snapshot.id)?;
    assert!(output.stdout.contains("pty-ok"));
    Ok(())
}

#[test]
fn manager_rejects_resize_for_pipe_process() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
    let snapshot = manager.spawn_managed(
        &command(&["/bin/cat"])?,
        ExecutionId("exec-test".to_string()),
    )?;

    let err = manager
        .resize(&snapshot.id, TerminalSize { rows: 20, cols: 80 })
        .err();
    assert!(matches!(err, Some(LocalProcessRuntimeError::NotPty(_))));
    manager.terminate(&snapshot.id)?;
    Ok(())
}

#[test]
fn manager_interrupts_managed_process() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
    let snapshot = manager.spawn_managed(
        &command(&["/bin/sh", "-c", "while true; do sleep 1; done"])?,
        ExecutionId("exec-test".to_string()),
    )?;

    let interrupted = manager.interrupt(&snapshot.id)?;
    assert_eq!(interrupted.status, ManagedProcessStatus::Running);
    wait_until(|| {
        manager
            .get(&snapshot.id)
            .is_ok_and(|snapshot| snapshot.status == ManagedProcessStatus::Exited)
    });
    let snapshot = manager.get(&snapshot.id)?;
    assert_ne!(snapshot.exit_code, Some(0));
    Ok(())
}
