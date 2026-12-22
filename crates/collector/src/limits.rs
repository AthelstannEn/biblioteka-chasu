//! Межі ресурсів, які тримає сама Windows, а не наш код.
//!
//! Збирач кладе себе в об'єкт завдання (Job Object) з жорсткою межею CPU і
//! пам'яті: навіть якщо в коді буде помилка (нескінченний цикл, витік), ОС не
//! дасть процесу взяти більше. Це й відповідь на питання «чи не майнить»:
//! майнінгу потрібні ядра на 100 %, а тут стеля 5 % усього процесора.
//! Плюс режим ефективності (EcoQoS + найнижчий пріоритет) — у Диспетчері
//! завдань біля процесу видно зелений листочок.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::*;

/// Стеля CPU для всього збирача, % від усіх ядер. Звичайна робота — < 0,5 %.
pub const CPU_CAP_PERCENT: u32 = 5;
/// Стеля пам'яті (commit) процесу. Звичайна робота — ~5 МБ приватної пам'яті.
pub const MEMORY_CAP_MB: usize = 64;

pub struct Applied {
    pub job: bool,
    pub eco: bool,
}

pub fn apply() -> Applied {
    Applied { job: unsafe { job().is_ok() }, eco: unsafe { eco().is_ok() } }
}

unsafe fn job() -> windows::core::Result<()> {
    let job: HANDLE = CreateJobObjectW(None, None)?;

    let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // SILENT_BREAKAWAY: програми, які користувач відкриває з меню (провідник, консоль
    // з підсумком), не потрапляють під наші межі — межі стосуються лише збирача.
    ext.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
    ext.ProcessMemoryLimit = MEMORY_CAP_MB * 1024 * 1024;
    SetInformationJobObject(
        job,
        JobObjectExtendedLimitInformation,
        &ext as *const _ as *const _,
        std::mem::size_of_val(&ext) as u32,
    )?;

    let mut cpu = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
        ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
        ..Default::default()
    };
    // CpuRate — у сотих частках відсотка від усіх процесорів.
    cpu.Anonymous.CpuRate = CPU_CAP_PERCENT * 100;
    SetInformationJobObject(
        job,
        JobObjectCpuRateControlInformation,
        &cpu as *const _ as *const _,
        std::mem::size_of_val(&cpu) as u32,
    )?;

    AssignProcessToJobObject(job, GetCurrentProcess())?;
    // Дескриптор навмисно не закриваємо: завдання живе, доки живе процес.
    Ok(())
}

unsafe fn eco() -> windows::core::Result<()> {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    };
    SetProcessInformation(
        GetCurrentProcess(),
        ProcessPowerThrottling,
        &state as *const _ as *const _,
        std::mem::size_of_val(&state) as u32,
    )?;
    SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS)?;
    Ok(())
}
