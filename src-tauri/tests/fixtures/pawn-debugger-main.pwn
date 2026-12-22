// Реальный fixture для проверки CompuPhase AMX VM и SA-MP 32-bit cell ABI.
main()
{
    return 12345;
}

public DebuggerProbe()
{
    return 67890;
}

// Проверяет, что бесконечный цикл останавливается лимитом VM.
public DebuggerBudgetProbe()
{
    while (true) {
    }
}
