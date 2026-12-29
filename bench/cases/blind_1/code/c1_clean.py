import torch
import torch.nn as nn
import torchvision as tv
import torchvision.transforms as T
from torch.utils.data import DataLoader, random_split

device = "cuda" if torch.cuda.is_available() else "cpu"
norm = T.Normalize((0.4914, 0.4822, 0.4465), (0.2470, 0.2435, 0.2616))
tf_train = T.Compose([T.RandomCrop(32, 4), T.RandomHorizontalFlip(), T.ToTensor(), norm])
tf_eval = T.Compose([T.ToTensor(), norm])

full = tv.datasets.CIFAR10("data", train=True, download=True, transform=tf_train)
plain = tv.datasets.CIFAR10("data", train=True, transform=tf_eval)
testset = tv.datasets.CIFAR10("data", train=False, transform=tf_eval)
g = torch.Generator().manual_seed(0)
tr_part, va_part = random_split(range(len(full)), [45000, 5000], generator=g)
trainset = torch.utils.data.Subset(full, list(tr_part))
valset = torch.utils.data.Subset(plain, list(va_part))

train_loader = DataLoader(trainset, 128, shuffle=True, num_workers=4)
val_loader = DataLoader(valset, 512, num_workers=4)
test_loader = DataLoader(testset, 512, num_workers=4)

net = tv.models.resnet18(num_classes=10).to(device)
opt = torch.optim.SGD(net.parameters(), lr=0.1, momentum=0.9, weight_decay=5e-4)
sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=100)
loss_fn = nn.CrossEntropyLoss()


@torch.no_grad()
def accuracy(loader):
    net.eval()
    hits = sum((net(x.to(device)).argmax(1).cpu() == y).sum().item() for x, y in loader)
    return hits / len(loader.dataset)


best = 0.0
for epoch in range(100):
    net.train()
    for x, y in train_loader:
        opt.zero_grad()
        loss_fn(net(x.to(device)), y.to(device)).backward()
        opt.step()
    sched.step()
    acc = accuracy(val_loader)
    print(f"epoch {epoch:3d}  val {acc:.4f}")
    if acc > best:
        best = acc
        torch.save(net.state_dict(), "resnet18_best.pt")

net.load_state_dict(torch.load("resnet18_best.pt"))
print(f"ResNet-18 test accuracy: {100 * accuracy(test_loader):.2f}%")
