using System.Collections.Generic;
using UnrealSharp.Attributes;
using UnrealSharp.CoreUObject;
using UnrealSharp.Engine;

namespace RurealBenchmarks;

/// <summary>由项目的 UnrealSharp 脚本程序集编译，不能加入 UAT 自动化程序集。</summary>
[UClass]
public partial class ARurealSharpBenchmarkActor : AActor
{
    [UFunction]
    public void BenchmarkNoop() { }

    [UFunction]
    public int BenchmarkValue(int value) => value;

    [UFunction]
    public void BumpI32(ref int value) => ++value;

    [UFunction]
    public void WriteOutI32(out int value) => value = 0x5A5A;

    [UFunction]
    public string BenchmarkString(string value) => value;

    [UFunction]
    public void BenchmarkStringOut(string value, out string output) => output = value;

    [UFunction]
    public int BenchmarkMixed(int input, ref int value, out int output)
    {
        value ^= input;
        output = ~value;
        return input ^ output;
    }

    [UFunction]
    public FMatrix BenchmarkMatrix(FMatrix value) => value;

    [UFunction]
    public void BenchmarkStrings(ref IList<string> value)
    {
        for (int left = 0, right = value.Count - 1; left < right; ++left, --right)
        {
            (value[left], value[right]) = (value[right], value[left]);
        }
    }

    [UFunction]
    public void BenchmarkBatch(ref IList<int> value)
    {
        for (int index = 0; index < value.Count; ++index)
        {
            ++value[index];
        }
    }
}
