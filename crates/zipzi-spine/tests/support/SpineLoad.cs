#:property PublishAot=false
#:project ../../../../third_party/spine-runtimes/spine-csharp/spine-csharp.csproj

using Spine;

using var reader = File.OpenText(args[0]);
var data = new SkeletonJson().ReadSkeletonData(reader);
if (string.IsNullOrEmpty(data.Hash) || data.FindBone("arm") == null)
    throw new InvalidDataException("Expected a skeleton hash and an arm bone.");
